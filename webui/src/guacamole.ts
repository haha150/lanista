import type { ConnectMachine, GuacamoleStatus } from './api/types';
import type { LanistaClient } from './api/client';
import type { StorageLike } from './api/settings';

/** Guacamole's own page saves the hash of a share link here before it sends somebody without a session to the web UI. */
const HASH_KEY = 'guacamole-hash';

/** Guacamole has a connection per login, so it needs one that Lanista knows. */
export function inGuacamole(state: GuacamoleStatus['state'] | undefined, m: ConnectMachine): boolean {
  return state === 'running' && m.poweredOn && m.ip !== '' && m.os !== '' && m.logins.length > 0;
}

/** Call it directly in a click handler: browsers block a tab that opens later, when the address is there. */
export async function openInTab(address: () => Promise<string>, open: () => Window | null = () => window.open('', '_blank')): Promise<void> {
  const tab = open();
  if (!tab) throw new Error('Your browser blocked the new tab. Allow pop-ups for this site and try again.');
  tab.opener = null;
  try {
    tab.location.replace(await address());
  } catch (e) {
    tab.close();
    throw e;
  }
}

/** Where somebody without a Guacamole session goes: to the share link they opened, or to the overview. */
export async function guacamoleAddress(client: Pick<LanistaClient, 'openGuacamole'>, storage: StorageLike = sessionStorage): Promise<string> {
  const hash = storage.getItem(HASH_KEY);
  const address = await client.openGuacamole();
  storage.removeItem(HASH_KEY);
  return hash?.startsWith('#/') ? address.replace(/#.*$/, '') + hash : address;
}
