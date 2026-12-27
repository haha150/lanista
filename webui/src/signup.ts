import type { StorageLike } from './api/settings';

const KEY = 'lanista.signup';

/** What this browser remembers of somebody who signed up, so that they can come back later. Never the password. */
export interface Ticket {
  invite: string;
  ticket: string;
}

/** The ticket of this link. */
export function loadTicket(invite: string, storage: StorageLike = localStorage): string {
  try {
    const saved = JSON.parse(storage.getItem(KEY) ?? 'null') as Partial<Ticket> | null;
    return saved?.invite === invite && typeof saved.ticket === 'string' ? saved.ticket : '';
  } catch {
    return '';
  }
}

export function saveTicket(ticket: Ticket, storage: StorageLike = localStorage): void {
  storage.setItem(KEY, JSON.stringify(ticket));
}

export function clearTicket(storage: StorageLike = localStorage): void {
  storage.removeItem(KEY);
}

/** What is wrong with a new password. The server counts bytes. */
export function passwordProblem(password: string, again: string): string {
  const length = new TextEncoder().encode(password).length;
  if (length < 8) return 'The password must have at least 8 characters';
  if (length > 71) return 'The password is too long: 71 characters at most, and fewer with special ones';
  return password === again ? '' : 'The passwords are not the same';
}
