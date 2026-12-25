import { createContext, useContext } from 'react';
import type { ClientSettings, LanistaClient } from './api/client';
import type { User } from './api/types';

export interface Session {
  client: LanistaClient;
  settings: ClientSettings;
  user: User;
  updateSettings: (patch: Partial<ClientSettings>) => void;
  logout: () => void;
}

/** Window event: a range was created or deleted, so lists of ranges are out of date. */
export const RANGES_CHANGED = 'lanista-ranges-changed';

export const SessionContext = createContext<Session | null>(null);

export function useSession(): Session {
  const s = useContext(SessionContext);
  if (!s) throw new Error('useSession outside SessionContext');
  return s;
}
