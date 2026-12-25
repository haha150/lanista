// Light, dark, or whatever the computer uses. styles.css has both colours of everything (light-dark()).
import { useState } from 'react';
import type { StorageLike } from './api/settings';

export type Theme = 'auto' | 'light' | 'dark';
export const THEMES: Theme[] = ['auto', 'light', 'dark'];
const KEY = 'lanista.theme';

export function loadTheme(storage: StorageLike = localStorage): Theme {
  const t = storage.getItem(KEY) as Theme;
  return THEMES.includes(t) ? t : 'auto';
}

export function saveTheme(theme: Theme, storage: StorageLike = localStorage): void {
  if (theme === 'auto') storage.removeItem(KEY);
  else storage.setItem(KEY, theme);
}

export function applyTheme(theme: Theme): void {
  if (theme === 'auto') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
}

export function useTheme(): [Theme, (t: Theme) => void] {
  const [theme, setTheme] = useState(loadTheme);
  return [
    theme,
    (t) => {
      saveTheme(t);
      applyTheme(t);
      setTheme(t);
    },
  ];
}
