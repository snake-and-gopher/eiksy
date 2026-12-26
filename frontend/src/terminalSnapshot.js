// Called only by a user gesture. Read the active screen, never the whole scrollback.
export function terminalSnapshot(term) {
  let text = term.getSelection();
  const selected = !!text;
  if (!selected) {
    const buffer = term.buffer.active;
    for (let i = 0; i < term.rows; i++) {
      const line = buffer.getLine(buffer.viewportY + i);
      if (!line) break;
      if (i && !line.isWrapped) text += '\n';
      text += line.translateToString(true);
    }
  }
  text = text.replace(/\r\n?/g, '\n').replace(/[\p{Cc}\p{Cf}]/gu, c => c === '\n' || c === '\t' ? c : ' ').trimEnd();
  if (/PRIVATE KEY/i.test(text)) throw new Error('Select text without private key material.');
  text = text.replace(/^.*(?:password|passwd|secret|token|api[_-]?key|authorization|cookie|bearer|:\/\/[^/ ]+@).*$/gim,'[redacted]')
    .replace(/[a-zA-Z0-9_+/=-]{32,}/g,'[redacted]');
  if (!text.trim()) throw new Error('The terminal is empty.');
  return { text: text.slice(-8000), selected, truncated: text.length > 8000 };
}
