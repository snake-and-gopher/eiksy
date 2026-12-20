export function parentDirectory(path: string): string {
  let current = path.replace(/\/+$/, '');
  while (current.endsWith('/.')) current = current.slice(0, -2).replace(/\/+$/, '');
  if (!current) return '/';
  const separator = current.lastIndexOf('/');
  const leaf = current.slice(separator + 1);
  if (leaf === '..') return current + '/..';
  if (leaf === '.') return '..';
  if (separator < 0) return '.';
  return current.slice(0, separator) || '/';
}
