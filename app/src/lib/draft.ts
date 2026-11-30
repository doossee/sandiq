// What the main window must know when the vault is locked from outside it
// (menu bar, auto-lock): whether an entry is being edited, and how to ask.

export const draft: {
  /** An entry is open in the editor with unsaved changes. */
  dirty: boolean;
  /** Set by the main window: lock after the usual «unsaved changes» question. */
  requestLock: (() => void) | null;
} = { dirty: false, requestLock: null };

const LOST_KEY = "sandiq.draftLost";

/** The vault locked while an edit was open: remember to say so after unlocking. */
export function noteDraftLost(): void {
  try {
    sessionStorage.setItem(LOST_KEY, "1");
  } catch {
    /* storage unavailable: nothing to say later */
  }
}

/** Whether an edit was lost to a lock; clears the note. */
export function takeDraftLost(): boolean {
  try {
    const lost = sessionStorage.getItem(LOST_KEY) === "1";
    sessionStorage.removeItem(LOST_KEY);
    return lost;
  } catch {
    return false;
  }
}
