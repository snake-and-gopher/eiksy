package securestorage

import (
	"encoding/base64"
	"encoding/json"
	"testing"

	"golang.org/x/crypto/chacha20poly1305"
)

func TestLegacySecureStorageV1GoldenVectors(t *testing.T) {
	const password = "test-master-password"
	const wrappedFixture = `{"version":1,"salt":"AAECAwQFBgcICQoLDA0ODw==","nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"SPUvNjl/DKuESqC0dfOeIQda0JLoATgsS8Z3ErgQbQf6Hlh8nXfGLSPWJX0DklK6"}`
	const secretFixture = `{"version":1,"nonce":"AAECAwQFBgcICQoLDA0ODxAREhMUFRYX","ciphertext":"R7flEFGb73GA9XgwjD3tY5VWsPSmLWtZDu2ZyjHghsMGmRYZmA=="}`

	salt := make([]byte, saltSize)
	nonce := make([]byte, chacha20poly1305.NonceSizeX)
	for index := range salt {
		salt[index] = byte(index)
	}
	for index := range nonce {
		nonce[index] = byte(index)
	}
	masterKey := make([]byte, masterKeySize)
	for index := range masterKey {
		masterKey[index] = 0x5a
	}

	derived := deriveKey(password, salt)
	wrappingCipher, err := chacha20poly1305.NewX(derived)
	if err != nil {
		t.Fatalf("create wrapping cipher: %v", err)
	}
	wrappedCiphertext := wrappingCipher.Seal(nil, nonce, masterKey, nil)
	wrapped, err := json.Marshal(wrappedMasterKeyRecord{
		Version: 1,
		Salt: base64.StdEncoding.EncodeToString(salt),
		Nonce: base64.StdEncoding.EncodeToString(nonce),
		Ciphertext: base64.StdEncoding.EncodeToString(wrappedCiphertext),
	})
	if err != nil {
		t.Fatalf("marshal wrapped master key: %v", err)
	}
	if string(wrapped) != wrappedFixture {
		t.Fatalf("wrapped master-key vector changed: %s", wrapped)
	}

	secretCipher, err := chacha20poly1305.NewX(masterKey)
	if err != nil {
		t.Fatalf("create secret cipher: %v", err)
	}
	secretCiphertext := secretCipher.Seal(nil, nonce, []byte("legacy-secret-fixture"), nil)
	secret, err := json.Marshal(encryptedSecretRecord{
		Version: 1,
		Nonce: base64.StdEncoding.EncodeToString(nonce),
		Ciphertext: base64.StdEncoding.EncodeToString(secretCiphertext),
	})
	if err != nil {
		t.Fatalf("marshal encrypted secret: %v", err)
	}
	if string(secret) != secretFixture {
		t.Fatalf("encrypted-secret vector changed: %s", secret)
	}

	unwrapped, err := unwrapMasterKey(password, wrappedFixture)
	if err != nil {
		t.Fatalf("unwrap golden master key: %v", err)
	}
	if string(unwrapped) != string(masterKey) {
		t.Fatal("golden master-key plaintext mismatch")
	}
	plaintext, err := decryptSecret(masterKey, secretFixture)
	if err != nil {
		t.Fatalf("decrypt golden secret: %v", err)
	}
	if plaintext != "legacy-secret-fixture" {
		t.Fatalf("golden secret plaintext mismatch: %q", plaintext)
	}
}
