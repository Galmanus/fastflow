// A player's calls live on this device only: the side, the salt and the Falcon signing
// key are what make a call theirs. Losing them means losing the call, so the page offers
// a backup file. Practice rounds keep theirs in memory and forget them on reload.
import { useEffect, useState } from "react";
import { practice } from "./node.js";

const TICKETS = "sealed-tickets-v2";
const KEYS = "sealed-keys-v1";
const KEEP = 300;

const mem = {};
const memory = { getItem: (k) => mem[k] ?? null, setItem: (k, v) => void (mem[k] = v) };
const box = () => (practice() ? memory : localStorage);
const read = (k, empty) => {
  try {
    return JSON.parse(box().getItem(k)) || empty;
  } catch {
    return empty;
  }
};

export const load = () => read(TICKETS, []);

export function save(list) {
  box().setItem(TICKETS, JSON.stringify(list.slice(0, KEEP)));
  dispatchEvent(new Event("sealed-tickets"));
}

export function upsert(t) {
  const list = load();
  const i = list.findIndex((x) => x.commitment === t.commitment);
  if (i >= 0) list[i] = { ...list[i], ...t };
  else list.unshift(t);
  save(list);
  return list;
}

export function remove(commitment) {
  save(load().filter((x) => x.commitment !== commitment));
}

/** One Falcon key per device, made on first use. Calls point at it by its hash. */
export function deviceKey(f) {
  const keys = read(KEYS, {});
  const [hash] = Object.keys(keys);
  if (hash) return { key_hash: hash, ...keys[hash] };
  const k = JSON.parse(f.keygen());
  keys[k.key_hash] = { sk: k.sk, vk: k.vk };
  box().setItem(KEYS, JSON.stringify(keys));
  return k;
}

/** The signing key of a call: its own (older calls carry one) or the device key it points at. */
export function keyOf(t) {
  if (t.sk) return { sk: t.sk, vk: t.vk };
  return read(KEYS, {})[t.key_hash] || null;
}

export function useTickets() {
  const [list, setList] = useState(load);
  useEffect(() => {
    const on = () => setList(load());
    addEventListener("sealed-tickets", on);
    return () => removeEventListener("sealed-tickets", on);
  }, []);
  return list;
}

export function backup() {
  const blob = new Blob([JSON.stringify({ tickets: load(), keys: read(KEYS, {}) }, null, 2)], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = "sealed-calls-backup.json";
  a.click();
  URL.revokeObjectURL(a.href);
}
