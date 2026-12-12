package app

import (
	"context"
	"errors"
	"fmt"
	"path"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"time"

	"eiksy/internal/domain/sessions"
	"eiksy/internal/domain/settings"
	sftpdomain "eiksy/internal/domain/sftp"
	"eiksy/internal/domain/workspace"
	"eiksy/internal/securestorage"
)

func (s *Service) CreateSessionProfileInput(input sessions.ProfileInput) error {
	profile := sessions.Profile{
		ID: strings.TrimSpace(input.ID), Name: input.Name, Group: input.Group, Tags: input.Tags,
		Favorite: input.Favorite, ProtocolID: input.ProtocolID, Host: input.Host,
		Port: input.Port, Username: input.Username, SecretRef: input.SecretRef,
		Options: input.Options, LastLaunchedAt: input.LastLaunchedAt,
	}
	if profile.ID == "" { profile.ID = s.nextProfileID(profile.Name) }
	if err := s.CreateSessionProfile(profile); err != nil {
		return err
	}
	if existing, ok := s.store.SessionProfile(profile.ID); ok {
		if strings.TrimSpace(input.Password) != "" {
			if err := s.store.StoreSecret(securestorage.SessionPasswordKey(existing.ID), strings.TrimSpace(input.Password)); err != nil { return err }
		}
		if strings.TrimSpace(input.KeyPassphrase) != "" {
			if err := s.store.StoreSecret(securestorage.SessionKeyPassphraseKey(existing.ID), strings.TrimSpace(input.KeyPassphrase)); err != nil { return err }
		}
		switch strings.ToLower(strings.TrimSpace(input.Options["auth_method"])) {
		case "key":
			_ = s.store.DeleteSecret(securestorage.SessionPasswordKey(existing.ID))
		case "password":
			_ = s.store.DeleteSecret(securestorage.SessionKeyPassphraseKey(existing.ID))
		case "kerberos":
			_ = s.store.DeleteSecret(securestorage.SessionPasswordKey(existing.ID))
			_ = s.store.DeleteSecret(securestorage.SessionKeyPassphraseKey(existing.ID))
		}
	}
	return s.CreateSessionProfile(profile)
}

func (s *Service) CreateSessionProfile(profile sessions.Profile) error {
	mutator, ok := s.store.(sessionProfileMutator)
	if !ok {
		return fmt.Errorf("session profiles are read-only")
	}

	profile = normalizeProfile(profile)
	if err := s.validateProfile(profile); err != nil {
		s.EmitLog("warn", fmt.Sprintf("Session profile validation failed: %v", err))
		return err
	}
	if profile.ID == "" {
		profile.ID = s.nextProfileID(profile.Name)
	}
	if existing, found := s.store.SessionProfile(profile.ID); found {
		if profile.LastLaunchedAt == "" {
			profile.LastLaunchedAt = existing.LastLaunchedAt
		}
	}

	if err := mutator.UpsertSessionProfile(profile); err != nil {
		s.EmitLog("error", fmt.Sprintf("Failed to save session profile %q: %v", profile.Name, err))
		return err
	}
	s.EmitLog("info", fmt.Sprintf("Session profile %q saved", profile.Name))
	return nil
}

func (s *Service) DeleteSessionProfile(id string) error {
	mutator, ok := s.store.(sessionProfileMutator)
	if !ok {
		return fmt.Errorf("session profiles are read-only")
	}
	id = strings.TrimSpace(id)
	if id == "" {
		return fmt.Errorf("session profile id is required")
	}
	if err := mutator.DeleteSessionProfile(id); err != nil {
		return err
	}
	// A deleted profile must not leave orphaned credentials behind.
	_ = s.store.DeleteSecret(securestorage.SessionPasswordKey(id))
	_ = s.store.DeleteSecret(securestorage.SessionKeyPassphraseKey(id))
	return nil
}

func (s *Service) LaunchSession(profileID string) (RuntimeSessionView, error) {
	profile, ok := s.store.SessionProfile(profileID)
	if !ok {
		return RuntimeSessionView{}, fmt.Errorf("session profile %q not found", profileID)
	}

	tab := workspace.Tab{
		ID:          fmt.Sprintf("%s-%d", profile.ProtocolID, time.Now().UTC().UnixNano()),
		Title:       profile.Name,
		ProtocolID:  profile.ProtocolID,
		ProfileID:   profile.ID,
		Status:      "connecting",
		Description: fmt.Sprintf("%s / %s@%s:%d", profile.ProtocolID, profile.Username, profile.Host, profile.Port),
	}

	s.store.OpenRuntimeTab(tab)
	if err := s.store.RecordLaunch(profile.ID); err != nil {
		_ = s.store.CloseRuntimeTab(tab.ID)
		return RuntimeSessionView{}, fmt.Errorf("record session launch: %w", err)
	}

	return RuntimeSessionView(tab), nil
}

func (s *Service) ReconnectSession(sessionID string) error {
	 tab, ok := s.runtimeTab(sessionID)
	 if !ok {
		 return fmt.Errorf("active session %q not found", sessionID)
	 }
	 profile, ok := s.store.SessionProfile(tab.ProfileID)
	 if !ok {
		 return fmt.Errorf("session profile %q not found", tab.ProfileID)
	 }
	 switch profile.ProtocolID {
	 case "ssh":
		 return s.ConnectSSH(s.resolveContext(nil), sessionID, profile.ID)
	 case "sftp":
		 if s.sftpManager == nil {
			 return fmt.Errorf("sftp manager is not configured")
		 }
		 if err := s.sftpManager.Disconnect(sessionID); err != nil {
			 return fmt.Errorf("disconnect SFTP session: %w", err)
		 }
		 _ = s.updateTabStatus(sessionID, "connecting")
		 profile, err := s.profileWithSecrets(profile)
		 if err != nil { _ = s.updateTabStatus(sessionID, "error"); return err }
		 credential, err := s.profileCredential(profile)
		 if err != nil { _ = s.updateTabStatus(sessionID, "error"); return err }
		 if err := s.sftpManager.Connect(s.resolveContext(nil), sessionID, profile.Host, profile.Port, profile.Username, credential, profile.Options); err != nil {
			 _ = s.updateTabStatus(sessionID, "error")
			 return fmt.Errorf("connect SFTP: %w", err)
		 }
		 return s.updateTabStatus(sessionID, "connected")
	 default:
		 return fmt.Errorf("session protocol %q cannot be reconnected", profile.ProtocolID)
	 }
}

func (s *Service) ConnectSession(sessionID string) error {
	tab, ok := s.runtimeTab(sessionID)
	if !ok {
		return fmt.Errorf("active session %q not found", sessionID)
	}
	profile, ok := s.store.SessionProfile(tab.ProfileID)
	if !ok {
		_ = s.updateTabStatus(sessionID, "error")
		return fmt.Errorf("session profile %q not found", tab.ProfileID)
	}

	switch profile.ProtocolID {
	case "ssh":
		return s.ConnectSSH(s.resolveContext(nil), sessionID, profile.ID)
	case "sftp":
		if s.sftpManager == nil {
			_ = s.updateTabStatus(sessionID, "error")
			return fmt.Errorf("sftp manager is not configured")
		}
		_ = s.updateTabStatus(sessionID, "connecting")
		profile, err := s.profileWithSecrets(profile)
		if err != nil {
			_ = s.updateTabStatus(sessionID, "error")
			return err
		}
		credential, err := s.profileCredential(profile)
		if err != nil {
			_ = s.updateTabStatus(sessionID, "error")
			return err
		}
		if err := s.sftpManager.Connect(s.resolveContext(nil), sessionID, profile.Host, profile.Port, profile.Username, credential, profile.Options); err != nil {
			_ = s.updateTabStatus(sessionID, "error")
			return fmt.Errorf("connect SFTP: %w", err)
		}
		return s.updateTabStatus(sessionID, "connected")
	default:
		_ = s.updateTabStatus(sessionID, "error")
		return fmt.Errorf("session protocol %q cannot be connected", profile.ProtocolID)
	}
}

func (s *Service) DisconnectSession(sessionID string) error {
	if _, ok := s.runtimeTab(sessionID); !ok {
		return fmt.Errorf("active session %q not found", sessionID)
	}

	var firstErr error
	if s.sshManager != nil {
		if err := s.sshManager.Disconnect(sessionID); err != nil && firstErr == nil {
			firstErr = fmt.Errorf("disconnect SSH: %w", err)
		}
	}
	if s.sftpManager != nil {
		if err := s.sftpManager.Disconnect(sessionID); err != nil && firstErr == nil {
			firstErr = fmt.Errorf("disconnect SFTP: %w", err)
		}
	}
	if firstErr != nil {
		_ = s.updateTabStatus(sessionID, "error")
		return firstErr
	}
	return s.updateTabStatus(sessionID, "disconnected")
}

func (s *Service) CloseSession(sessionID string) error {
	if ok := s.store.CloseRuntimeTab(sessionID); !ok {
		return fmt.Errorf("active session %q not found", sessionID)
	}
	if s.sshManager != nil {
		_ = s.sshManager.Disconnect(sessionID)
	}
	if s.sftpManager != nil {
		_ = s.sftpManager.Disconnect(sessionID)
	}
	return nil
}

func (s *Service) ConnectSSH(ctx context.Context, tabID, profileID string) error {
	if s.sshManager == nil {
		return fmt.Errorf("ssh manager is not configured")
	}
	profile, ok := s.store.SessionProfile(profileID)
	if !ok {
		return fmt.Errorf("session profile %q not found", profileID)
	}
	if profile.ProtocolID != "ssh" {
		return fmt.Errorf("session profile %q does not use ssh", profileID)
	}

	s.sshManager.SetOutputHandler(tabID, func(data string) {
		s.emitFn(fmt.Sprintf("terminal:output:%s", tabID), map[string]string{"data": data})
	})
	_ = s.updateTabStatus(tabID, "connecting")
	profile, err := s.profileWithSecrets(profile)
	if err != nil {
		_ = s.updateTabStatus(tabID, "error")
		return err
	}
	profile = s.applySSHForwardingSettings(profile)
	s.EmitLog("info", fmt.Sprintf("Connecting SSH to %s@%s:%d", profile.Username, profile.Host, profile.Port))
	credential, err := s.profileCredential(profile)
	if err != nil {
		_ = s.updateTabStatus(tabID, "error")
		return err
	}
	if err := s.sshManager.Connect(s.resolveContext(ctx), tabID, profile.Host, profile.Port, profile.Username, credential, profile.Options); err != nil {
		s.EmitLog("error", fmt.Sprintf("SSH connection to %s@%s:%d failed: %v", profile.Username, profile.Host, profile.Port, err))
		_ = s.updateTabStatus(tabID, "error")
		return err
	}
	s.EmitLog("info", fmt.Sprintf("SSH connected to %s@%s:%d", profile.Username, profile.Host, profile.Port))
	return s.updateTabStatus(tabID, "connected")
}

func (s *Service) SendSSHInput(tabID, data string) error {
	if s.sshManager == nil {
		return fmt.Errorf("ssh manager is not configured")
	}
	return s.sshManager.SendInput(tabID, data)
}

func (s *Service) ResizeTerminal(tabID string, cols, rows int) error {
	if s.sshManager == nil {
		return fmt.Errorf("ssh manager is not configured")
	}
	return s.sshManager.ResizeTerminal(tabID, cols, rows)
}

func (s *Service) DisconnectSSH(tabID string) error {
	if s.sshManager == nil {
		return fmt.Errorf("ssh manager is not configured")
	}
	if err := s.sshManager.Disconnect(tabID); err != nil {
		return err
	}
	return s.updateTabStatus(tabID, "disconnected")
}

func (s *Service) ListSFTPFiles(tabID, targetPath string) ([]sftpdomain.FileEntry, error) {
	if s.sftpManager == nil {
		return nil, fmt.Errorf("sftp manager is not configured")
	}
	if err := s.ensureSFTPConnection(tabID); err != nil {
		return nil, err
	}
	pathToList := strings.TrimSpace(targetPath)
	if pathToList == "" && s.sshManager != nil {
		currentDir, err := s.sshManager.GetCurrentDir(tabID)
		if err == nil && strings.TrimSpace(currentDir) != "" {
			pathToList = strings.TrimSpace(currentDir)
		}
	}
	if pathToList == "" {
		pathToList = "."
	}
	return s.sftpManager.ListDir(tabID, pathToList)
}

func (s *Service) NavigateSFTP(tabID, targetPath string) ([]sftpdomain.FileEntry, error) {
	return s.ListSFTPFiles(tabID, targetPath)
}

func (s *Service) ReadSFTPFile(tabID, filePath string) (string, error) {
	if s.sftpManager == nil {
		return "", fmt.Errorf("sftp manager is not configured")
	}
	if err := s.ensureSFTPConnection(tabID); err != nil {
		return "", err
	}
	filePath = strings.TrimSpace(filePath)
	if filePath == "" {
		return "", fmt.Errorf("file path is required")
	}
	return s.sftpManager.ReadFile(tabID, filePath)
}

func (s *Service) SaveSFTPFile(tabID, filePath, content string) error {
	if s.sftpManager == nil {
		return fmt.Errorf("sftp manager is not configured")
	}
	if err := s.ensureSFTPConnection(tabID); err != nil {
		return err
	}
	filePath = strings.TrimSpace(filePath)
	if filePath == "" {
		return fmt.Errorf("file path is required")
	}
	return s.sftpManager.WriteFile(tabID, filePath, content)
}

func (s *Service) UploadSFTPFiles(tabID, remoteDir string, localPaths []string) error {
	if s.sftpManager == nil {
		return fmt.Errorf("sftp manager is not configured")
	}
	if err := s.ensureSFTPConnection(tabID); err != nil {
		return err
	}
	remoteDir = strings.TrimSpace(remoteDir)
	if remoteDir == "" {
		return fmt.Errorf("remote directory is required")
	}
	if len(localPaths) == 0 {
		return fmt.Errorf("at least one local file is required")
	}
	for _, localPath := range localPaths {
		localPath = strings.TrimSpace(localPath)
		if localPath == "" {
			continue
		}
		remotePath := path.Join(remoteDir, filepath.Base(localPath))
		if err := s.sftpManager.UploadFile(tabID, localPath, remotePath); err != nil {
			return err
		}
	}
	return nil
}

func (s *Service) DownloadSFTPFiles(tabID, localDir string, remotePaths []string) error {
	if s.sftpManager == nil {
		return fmt.Errorf("sftp manager is not configured")
	}
	if err := s.ensureSFTPConnection(tabID); err != nil {
		return err
	}
	localDir = strings.TrimSpace(localDir)
	if localDir == "" {
		return fmt.Errorf("local directory is required")
	}
	if len(remotePaths) == 0 {
		return fmt.Errorf("at least one remote file is required")
	}
	for _, remotePath := range remotePaths {
		remotePath = strings.TrimSpace(remotePath)
		if remotePath == "" {
			continue
		}
		localPath := filepath.Join(localDir, path.Base(remotePath))
		if err := s.sftpManager.DownloadFile(tabID, remotePath, localPath); err != nil {
			return err
		}
	}
	return nil
}
func (s *Service) ensureSFTPConnection(tabID string) error {
	tab, ok := s.runtimeTab(tabID)
	if !ok {
		return fmt.Errorf("active session %q not found", tabID)
	}
	profile, ok := s.store.SessionProfile(tab.ProfileID)
	if !ok {
		return fmt.Errorf("session profile %q not found", tab.ProfileID)
	}
	if s.sftpManager.Connected(tabID) {
		return nil
	}
	profile, err := s.profileWithSecrets(profile)
	if err != nil {
		return err
	}
	credential, err := s.profileCredential(profile)
	if err != nil {
		return err
	}
	return s.sftpManager.Connect(s.resolveContext(nil), tabID, profile.Host, profile.Port, profile.Username, credential, profile.Options)
}

func (s *Service) runtimeTab(tabID string) (workspace.Tab, bool) {
	for _, tab := range s.store.RuntimeTabs() {
		if tab.ID == tabID {
			return tab, true
		}
	}
	return workspace.Tab{}, false
}

func (s *Service) updateTabStatus(tabID, status string) error {
	tab, ok := s.runtimeTab(tabID)
	if !ok {
		return fmt.Errorf("active session %q not found", tabID)
	}
	tab.Status = status
	s.store.OpenRuntimeTab(tab)
	return nil
}

func (s *Service) validateProfile(profile sessions.Profile) error {
	if strings.TrimSpace(profile.Name) == "" {
		return fmt.Errorf("session name is required")
	}
	if strings.TrimSpace(profile.ProtocolID) == "" {
		return fmt.Errorf("protocol is required")
	}
	if strings.TrimSpace(profile.Host) == "" {
		return fmt.Errorf("host is required")
	}
	if strings.TrimSpace(profile.Username) == "" {
		return fmt.Errorf("username is required")
	}
	if profile.Port <= 0 {
		return fmt.Errorf("port must be greater than 0")
	}
	if !s.protocolExists(profile.ProtocolID) {
		return fmt.Errorf("protocol %q is not supported", profile.ProtocolID)
	}
	return nil
}

func (s *Service) protocolExists(protocolID string) bool {
	for _, protocol := range s.store.Protocols() {
		if protocol.ID == protocolID {
			return true
		}
	}
	return false
}

var nonSlugPattern = regexp.MustCompile(`[^a-z0-9]+`)

func (s *Service) nextProfileID(name string) string {
	base := strings.Trim(nonSlugPattern.ReplaceAllString(strings.ToLower(name), "-"), "-")
	if base == "" {
		base = "session"
	}
	candidate := base
	counter := 2
	for {
		if _, exists := s.store.SessionProfile(candidate); !exists {
			return candidate
		}
		candidate = fmt.Sprintf("%s-%d", base, counter)
		counter++
	}
}

func normalizeProfile(profile sessions.Profile) sessions.Profile {
	profile.ID = strings.TrimSpace(profile.ID)
	profile.Name = strings.TrimSpace(profile.Name)
	profile.Group = ""
	profile.ProtocolID = strings.TrimSpace(strings.ToLower(profile.ProtocolID))
	profile.Host = strings.TrimSpace(profile.Host)
	profile.Username = strings.TrimSpace(profile.Username)
	profile.Options = cloneProfileOptionsWithoutCredentialSecrets(profile.Options)
	if profile.Port <= 0 {
		profile.Port = 22
	}
	profile.Tags = normalizeTags(profile.Tags)
	return profile
}

func (s *Service) applySSHForwardingSettings(profile sessions.Profile) sessions.Profile {
	if profile.ProtocolID != "ssh" {
		return profile
	}
	cfg := s.store.Settings()

	// Build the active forwarding rules from PortForwardRules.
	type ruleEntry struct {
		localPorts string
		remoteHost string
		remotePort string
		hostID     string
	}
	var rules []ruleEntry
	for _, r := range cfg.PortForwardRules {
		if !r.Enabled {
			continue
		}
		p := strings.TrimSpace(r.LocalPort)
		rh := strings.TrimSpace(r.RemoteHost)
		rp := strings.TrimSpace(r.RemotePort)
		h := strings.TrimSpace(r.HostID)
		if p != "" && h != "" && rh != "" {
			rules = append(rules, ruleEntry{localPorts: p, remoteHost: rh, remotePort: rp, hostID: h})
		}
	}
	if len(rules) == 0 {
		return profile
	}

	allSpecs := make([]string, 0)
	for _, rule := range rules {
		targetProfile, ok := s.store.SessionProfile(rule.hostID)
		if !ok || targetProfile.ProtocolID != "ssh" || strings.TrimSpace(targetProfile.Host) == "" {
			continue
		}
		remoteHost := rule.remoteHost
		if remoteHost == "" {
			remoteHost = strings.TrimSpace(targetProfile.Host)
		}
		remotePort := rule.remotePort
		spec := buildPortForwardSpecs(rule.localPorts, remoteHost, remotePort)
		if strings.TrimSpace(spec) != "" {
			allSpecs = append(allSpecs, spec)
		}
	}
	if len(allSpecs) == 0 {
		return profile
	}

	options := make(map[string]string, len(profile.Options)+1)
	for key, value := range profile.Options {
		options[key] = value
	}
	options["local_forwards"] = strings.Join(allSpecs, ",")
	profile.Options = options
	return profile
}

func buildPortForwardSpecs(localPorts, remoteHost, remotePort string) string {
	const maxRangeSpan = 256
	remoteHost = strings.TrimSpace(remoteHost)
	remotePort = strings.TrimSpace(remotePort)
	if remoteHost == "" {
		return ""
	}
	remotePortValue := 0
	if remotePort != "" {
		parsedRemotePort, err := strconv.Atoi(remotePort)
		if err != nil || parsedRemotePort <= 0 || parsedRemotePort > 65535 {
			return ""
		}
		remotePortValue = parsedRemotePort
	}
	parts := strings.Split(localPorts, ",")
	specs := make([]string, 0, len(parts))
	for _, part := range parts {
		token := strings.TrimSpace(part)
		if token == "" {
			continue
		}
		if strings.Contains(token, "-") {
			rangeParts := strings.SplitN(token, "-", 2)
			start := strings.TrimSpace(rangeParts[0])
			end := strings.TrimSpace(rangeParts[1])
			startPort, errStart := strconv.Atoi(start)
			endPort, errEnd := strconv.Atoi(end)
			if errStart == nil && errEnd == nil && startPort > 0 && endPort >= startPort && endPort <= 65535 && (endPort-startPort+1) <= maxRangeSpan {
				for port := startPort; port <= endPort; port++ {
					targetPort := remotePortValue
					if targetPort == 0 {
						targetPort = port
					}
					specs = append(specs, fmt.Sprintf("%d:%s:%d", port, remoteHost, targetPort))
				}
			}
			continue
		}
		port, err := strconv.Atoi(token)
		if err == nil && port > 0 && port <= 65535 {
			targetPort := remotePortValue
			if targetPort == 0 {
				targetPort = port
			}
			specs = append(specs, fmt.Sprintf("%d:%s:%d", port, remoteHost, targetPort))
		}
	}
	return strings.Join(specs, ",")
}

func sanitizeForwardPorts(value string) string {
	parts := strings.Split(value, ",")
	normalized := make([]string, 0, len(parts))
	for _, part := range parts {
		token := strings.TrimSpace(part)
		if token == "" {
			continue
		}
		normalized = append(normalized, token)
	}
	return strings.Join(normalized, ",")
}

func normalizeForwardRules(rules []settings.PortForwardRule) []settings.PortForwardRule {
	normalized := make([]settings.PortForwardRule, 0, len(rules))
	for _, rule := range rules {
		entry := rule
		entry.HostID = strings.TrimSpace(entry.HostID)
		entry.LocalPort = sanitizeForwardPorts(entry.LocalPort)
		entry.RemoteHost = strings.TrimSpace(entry.RemoteHost)
		entry.RemotePort = strings.TrimSpace(entry.RemotePort)
		normalized = append(normalized, entry)
	}
	return normalized
}

func normalizeTags(tags []string) []string {
	result := make([]string, 0, len(tags))
	seen := map[string]struct{}{}
	for _, tag := range tags {
		tag = strings.TrimSpace(tag)
		if tag == "" {
			continue
		}
		if _, ok := seen[tag]; ok {
			continue
		}
		seen[tag] = struct{}{}
		result = append(result, tag)
	}
	return result
}

// AcceptSSHHostKey trusts the pending unknown host key for the given tab and
// adds it to the known_hosts file, so that a subsequent ConnectSSH succeeds.
func (s *Service) AcceptSSHHostKey(tabID string) error {
	if s.sshManager == nil {
		return fmt.Errorf("ssh manager is not configured")
	}
	return s.sshManager.AcceptHostKey(tabID)
}
func (s *Service) profileWithSecrets(profile sessions.Profile) (sessions.Profile, error) {
	if strings.EqualFold(strings.TrimSpace(profile.Options["auth_method"]), "kerberos") {
		profile.Options = cloneProfileOptionsWithoutCredentialSecrets(profile.Options)
		return profile, nil
	}
	if strings.TrimSpace(profile.SecretRef) == "" {
		if _, err := s.store.LoadSecret(securestorage.SessionPasswordKey(profile.ID)); err != nil && !errors.Is(err, securestorage.ErrMasterPasswordRequired) {
			return sessions.Profile{}, err
		}
		if _, err := s.store.LoadSecret(securestorage.SessionKeyPassphraseKey(profile.ID)); err != nil && !errors.Is(err, securestorage.ErrMasterPasswordRequired) {
			return sessions.Profile{}, err
		}
	}
	profile.Options = cloneProfileOptionsWithoutCredentialSecrets(profile.Options)
	return profile, nil
}

func (s *Service) scrubProfilesForShell(profiles []sessions.Profile) []sessions.Profile {
	scrubbed := make([]sessions.Profile, 0, len(profiles))
	for _, profile := range profiles {
		clone := cloneSessionProfile(profile)
		clone.HasPassword = s.store.SecretExists(securestorage.SessionPasswordKey(clone.ID))
		clone.HasKeyPassphrase = s.store.SecretExists(securestorage.SessionKeyPassphraseKey(clone.ID))
		scrubbed = append(scrubbed, clone)
	}
	return scrubbed
}

func (s *Service) profileCredential(profile sessions.Profile) (string, error) {
	if strings.EqualFold(strings.TrimSpace(profile.Options["auth_method"]), "kerberos") {
		return "", nil
	}
	if strings.TrimSpace(profile.SecretRef) != "" {
		return s.resolveCredentialReference(profile.SecretRef)
	}
	key := securestorage.SessionPasswordKey(profile.ID)
	if strings.EqualFold(strings.TrimSpace(profile.Options["auth_method"]), "key") {
		key = securestorage.SessionKeyPassphraseKey(profile.ID)
	}
	value, err := s.store.LoadSecret(key)
	if err != nil {
		return "", err
	}
	return value, nil
}

func cloneProfileOptionsWithoutCredentialSecrets(options map[string]string) map[string]string {
	if options == nil {
		return nil
	}
	cloned := make(map[string]string, len(options))
	for key, value := range options {
		if key == "ssh_private_key_passphrase" {
			continue
		}
		cloned[key] = value
	}
	return cloned
}

func cloneSessionProfile(profile sessions.Profile) sessions.Profile {
	cloned := profile
	cloned.Tags = append([]string(nil), profile.Tags...)
	cloned.Options = cloneProfileOptionsWithoutCredentialSecrets(profile.Options)
	return cloned
}
