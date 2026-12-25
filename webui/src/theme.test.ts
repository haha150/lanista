import { expect, it } from 'vitest';
import { loadTheme, saveTheme } from './theme';

it('remembers the theme, and follows the computer by default', () => {
  const m = new Map<string, string>();
  const s = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) };
  expect(loadTheme(s)).toBe('auto');
  saveTheme('dark', s);
  expect(loadTheme(s)).toBe('dark');
  saveTheme('auto', s);
  expect(m.size).toBe(0);
  m.set('lanista.theme', 'pink');
  expect(loadTheme(s)).toBe('auto');
});
