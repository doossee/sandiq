// Putting values into page fields so that the page (and React, Vue, Angular…)
// notices them: the native value setter, then input and change events.

export function setFieldValue(input: HTMLInputElement, value: string): void {
  const w = input.ownerDocument.defaultView as (Window & typeof globalThis) | null;
  const proto = w ? w.HTMLInputElement.prototype : Object.getPrototypeOf(input);
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  try {
    input.focus({ preventScroll: true });
  } catch {
    /* not focusable */
  }
  if (setter) setter.call(input, value);
  else input.value = value;
  const E = w ? w.Event : Event;
  input.dispatchEvent(new E('input', { bubbles: true, composed: true }));
  input.dispatchEvent(new E('change', { bubbles: true }));
}

/** Writes a one-time code into one field or into one box per digit. */
export function setCodeValue(fields: HTMLInputElement[], code: string): void {
  if (fields.length === 1) {
    setFieldValue(fields[0]!, code);
    return;
  }
  fields.forEach((f, i) => setFieldValue(f, code[i] ?? ''));
}
