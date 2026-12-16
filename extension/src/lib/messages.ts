// Messages between the content script, the popup and the background worker.
// The background never takes a URL from these messages: it uses sender.url
// (the frame) and sender.tab.url (the tab).

export interface EntrySummary {
  id: string;
  title: string;
  username: string;
  /** 'exact_host' or 'same_site' (stored for another host of the same site). */
  match: string;
  /** Host of the stored address that matched. */
  host: string;
  has_otp: boolean;
}

/** Outcome of a request as the UI sees it. */
export type Status =
  | 'ok'
  | 'app-not-running'
  | 'host-missing'
  | 'host-forbidden'
  | 'host-failed'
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
  /** Sandiq could not compare the credentials yet (locked or not running). */
  blocked?: 'locked' | 'app-not-running';
}

/**
 * Origins of the frames between the sender and the tab
 * (`location.ancestorOrigins`); the app requires all of them to be on the
 * tab's site.
 */
export interface FrameChain {
  ancestors?: string[];
}

// content script -> background
export type ContentRequest =
  | ({ type: 'lookup' } & FrameChain)
  | ({ type: 'fill'; entry: string; confirmInsecure?: boolean } & FrameChain)
  | ({ type: 'totp'; entry: string; confirmInsecure?: boolean } & FrameChain)
  | { type: 'unlock' }
  | { type: 'status' }
  | ({ type: 'submitted'; username: string; password: string } & FrameChain)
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
  | { state: 'host-forbidden' }
  | { state: 'host-failed' }
  | { state: 'error'; code?: string; message?: string };

export const HOST_NAME = 'app.sandiq.host';
