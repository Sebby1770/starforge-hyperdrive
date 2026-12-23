/**
 * Compositions kept on this device.
 *
 * Entries are share-link query strings, so the vault inherits the share link's
 * parsing and clamping and can never hold a state a link could not.
 */

import {
  heldSearchParams,
  parseHeldPointer,
  parseHeldTime,
  parseInstrumentState,
  type HeldPointer,
  type InstrumentState
} from "./instrument-state";

const KEY = "starforge.vault.v1";
export const VAULT_LIMIT = 24;

export type VaultEntry = {
  query: string;
  state: InstrumentState;
  heldMs: number;
  pointer: HeldPointer;
};

type Store = Pick<Storage, "getItem" | "setItem">;

export function createVault(store: Store | null) {
  let queries = read(store);

  // Storage can be full or blocked; the vault then lasts for this visit only.
  const write = () => {
    try {
      store?.setItem(KEY, JSON.stringify(queries));
      return store !== null;
    } catch {
      return false;
    }
  };

  return {
    list(): VaultEntry[] {
      return queries.map((query) => ({
        query,
        state: parseInstrumentState(query),
        heldMs: parseHeldTime(query) ?? 0,
        pointer: parseHeldPointer(query)
      }));
    },
    /** Add to the front, dropping the oldest past the limit. False if unsaved. */
    add(state: InstrumentState, heldMs: number, pointer: HeldPointer = { x: 0, y: 0 }): boolean {
      const query = heldSearchParams(state, heldMs, pointer).toString();
      queries = [query, ...queries.filter((item) => item !== query)].slice(0, VAULT_LIMIT);
      return write();
    },
    remove(query: string) {
      queries = queries.filter((item) => item !== query);
      write();
    }
  };
}

function read(store: Store | null): string[] {
  try {
    const parsed: unknown = JSON.parse(store?.getItem(KEY) ?? "[]");
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === "string").slice(0, VAULT_LIMIT)
      : [];
  } catch {
    return [];
  }
}

/** `localStorage`, or null where even touching it throws. */
export function localStore(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
