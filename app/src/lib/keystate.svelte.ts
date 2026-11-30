// Caps Lock and keyboard layout, read from the keys typed into a password
// field: typing a master password blind is where these mistakes hide.

export interface KeyState {
  caps: boolean;
  layout: "ru" | "en" | null;
}

export function keyState(): { state: KeyState; onkey: (e: KeyboardEvent) => void } {
  const state = $state<KeyState>({ caps: false, layout: null });
  const onkey = (e: KeyboardEvent) => {
    if (e.getModifierState) state.caps = e.getModifierState("CapsLock");
    if (e.key && e.key.length === 1 && /[a-zA-Zа-яА-ЯёЁ]/.test(e.key)) state.layout = /[а-яА-ЯёЁ]/.test(e.key) ? "ru" : "en";
  };
  return { state, onkey };
}
