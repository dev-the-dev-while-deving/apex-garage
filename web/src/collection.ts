// The collection: builds the player has saved (a base car, its fitted parts and its paint), to come back to.
// Kept in the browser; accounts (v0.11) will sync it.

import type { Paint } from './livery.ts';

export interface SavedBuild {
  id: string;
  name: string;
  /// Stock car id the build starts from.
  car: string;
  /// Fitted parts: slot to part id.
  build: Record<string, string>;
  paint: Paint;
  /// The finished build's id (ghosts and best laps are kept under it).
  buildId: string;
  /// When it was saved, ms since 1970.
  at: number;
}

interface Store {
  get(key: string): string | null;
  set(key: string, value: string): void;
}

const KEY = 'apex.collection';
const MAX = 60;

export class Collection {
  private items: SavedBuild[];
  private store: Store;

  constructor(store: Store) {
    this.store = store;
    try {
      const v = JSON.parse(store.get(KEY) ?? '[]');
      this.items = Array.isArray(v) ? v.filter((b) => b && typeof b.id === 'string' && typeof b.car === 'string') : [];
    } catch {
      this.items = [];
    }
  }

  /// Newest first.
  list(): SavedBuild[] {
    return [...this.items].sort((a, b) => b.at - a.at);
  }

  get(id: string): SavedBuild | undefined {
    return this.items.find((b) => b.id === id);
  }

  /// Save a build (an existing id replaces that entry). Answers what was saved.
  save(b: Omit<SavedBuild, 'id' | 'at'> & { id?: string; at?: number }): SavedBuild {
    const name = b.name.trim().slice(0, 32).toUpperCase() || 'UNTITLED BUILD';
    const id = b.id ?? `c${Date.now().toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
    // Strictly increasing, so the newest is first even within one millisecond.
    const at = Math.max(Date.now(), ...this.items.map((x) => x.at + 1));
    const saved: SavedBuild = { ...b, id, name, at };
    this.items = [saved, ...this.items.filter((x) => x.id !== id)].slice(0, MAX);
    this.keep();
    return saved;
  }

  remove(id: string) {
    this.items = this.items.filter((b) => b.id !== id);
    this.keep();
  }

  private keep() {
    try {
      this.store.set(KEY, JSON.stringify(this.items));
    } catch {
      /* storage full or blocked: the collection lasts this visit */
    }
  }
}
