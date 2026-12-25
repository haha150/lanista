import type { ClientSettings } from './client';

const KEY = 'lanista.settings';

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export function loadSettings(storage: StorageLike = localStorage): ClientSettings | null {
  try {
    const raw = storage.getItem(KEY);
    if (!raw) return null;
    const s = JSON.parse(raw) as Partial<ClientSettings>;
    const apiKey = typeof s.apiKey === 'string' ? s.apiKey : '';
    const token = typeof s.token === 'string' && s.token ? s.token : undefined;
    if (!apiKey && !token) return null;
    return { baseUrl: typeof s.baseUrl === 'string' ? s.baseUrl : '', apiKey, ...(token ? { token } : {}), rangeID: s.rangeID || undefined };
  } catch {
    return null;
  }
}

export function saveSettings(s: ClientSettings, storage: StorageLike = localStorage): void {
  storage.setItem(KEY, JSON.stringify(s));
}

export function clearSettings(storage: StorageLike = localStorage): void {
  storage.removeItem(KEY);
}
