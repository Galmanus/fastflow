// A bettor's tickets live on this device only: side, salt and the Falcon signing
// key are what make a ticket theirs. Losing them means losing the ticket, so the
// page offers a backup file.

const KEY = "sealed-tickets-v2";

export function load() {
  try {
    return JSON.parse(localStorage.getItem(KEY)) || [];
  } catch {
    return [];
  }
}

export function save(list) {
  localStorage.setItem(KEY, JSON.stringify(list));
}

export function upsert(t) {
  const list = load();
  const i = list.findIndex((x) => x.commitment === t.commitment);
  if (i >= 0) list[i] = { ...list[i], ...t };
  else list.unshift(t);
  save(list);
  return list;
}

export function backup() {
  const blob = new Blob([JSON.stringify(load(), null, 2)], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = "sealed-tickets-backup.json";
  a.click();
  URL.revokeObjectURL(a.href);
}
