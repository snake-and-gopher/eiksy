// Keep the platform's existing order within each group.
export function sessionDirectory(profiles, query, favorite) {
  const terms = query.trim().toLowerCase().split(/\s+/);
  const pinned = [], rest = [];
  for (const p of profiles) {
    const address = (p.username ?? p.user) + '@' + p.host + ':' + p.port;
    const text = (p.name + ' ' + (p.searchText ?? address)).toLowerCase();
    if (terms.every(term => text.includes(term))) {
      (favorite(p.id) ? pinned : rest).push(p);
    }
  }
  return pinned.concat(rest);
}

export function favoriteButton(name, pinned, toggle) {
  const star = document.createElement('button');
  star.className = 'favorite';
  star.textContent = pinned ? '★' : '☆';
  star.title = 'Favorite ' + name;
  star.setAttribute('aria-label', star.title);
  star.setAttribute('aria-pressed', String(pinned));
  star.onclick = () => toggle(!pinned);
  return star;
}
