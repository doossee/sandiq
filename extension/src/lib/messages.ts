// Messages between the content script, the popup and the background worker.
// The background never takes a URL from these messages: it uses sender.url
// (the frame) and sender.tab.url (the tab).

export interface EntrySummary {
  id: string;
  title: string;
  username: string;
  match: string;
  has_otp: boolean;
}

/** Outcome of a request as the UI sees it. */
export type Status =
  | 'ok'
  | 'app-not-running'
  | 'host-missing'
  | 'not-paired'
  | 'pairing'
  | 'locked'
  | 'error';

export interface Failure {
  status: Exclude<Status, 'ok'>;
  code?: string;
  message?: string;
}

export type LookupReply =
  | { status: 'ok'; entries: EntrySummary[]; insecure: boolean; frameOk: boolean }
  | Failure;

export type FillReply = { status: 'ok'; username: string; password: string } | Failure;
export type TotpReply = { status: 'ok'; code: string; remaining: number } | Failure;

/** A save offer as the page sees it: no password. */
export interface SaveOffer {
  token: string;
  kind: 'new' | 'changed';
  site: string;
  title?: string;
  username: string;
}

// content script -> background
export type ContentRequest =
  | { type: 'lookup' }
  | { type: 'fill'; entry: string; confirmInsecure?: boolean }
  | { type: 'totp'; entry: string; confirmInsecure?: boolean }
  | { type: 'unlock' }
  | { type: 'status' }
  | { type: 'submitted'; username: string; password: string }
  | { type: 'page-ready' }
  | { type: 'save-decision'; token: string; save: boolean };

// background -> content script
export type ContentCommand =
  | { type: 'command'; name: 'fill-login' | 'insert-totp' }
  | { type: 'do-fill'; entry: string; broadcast?: boolean }
  | { type: 'do-totp'; entry: string; broadcast?: boolean }
  | { type: 'show-save-bar'; offer: SaveOffer };

export interface ActionResult {
  done: boolean;
  reason?: string;
}

// popup -> background
export type PopupRequest =
  | { type: 'popup-state'; tabId?: number }
  | { type: 'pair-start' }
  | { type: 'pair-wait' }
  | { type: 'popup-unlock' }
  | { type: 'popup-fill'; tabId: number; entry: string }
  | { type: 'popup-totp'; tabId: number; entry: string };

export type PopupState =
  | { state: 'unlocked'; site: string | null; entries: EntrySummary[]; insecure: boolean }
  | { state: 'locked' }
  | { state: 'not-paired' }
  | { state: 'pairing'; code: string }
  | { state: 'app-not-running' }
  | { state: 'host-missing' }
  | { state: 'error'; code?: string; message?: string };

export const HOST_NAME = 'app.sandiq.host';
