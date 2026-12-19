// Shared modal controller backed by native <dialog> elements and top-layer showModal() isolation.

export interface ModalOptions {
  /** Called when the user dismisses the dialog via Escape (native `cancel` event). */
  onCancel?: () => void;
  /** Preferred element to focus when opened (falls back to first visible focusable element). */
  initialFocus?: () => HTMLElement | null;
  /** Fallback element to focus on close if the saved opener is missing, hidden, or document.body. */
  fallbackFocus?: () => HTMLElement | null;
}

export interface DialogLike {
  open: boolean;
  isConnected?: boolean;
  classList: { remove: (...tokens: string[]) => void };
  showModal: () => void;
  close: () => void;
  addEventListener: (type: string, listener: (e: Event) => void) => void;
  querySelectorAll: (selector: string) => ArrayLike<Element>;
}

const FOCUSABLE =
  'button:not([disabled]):not([hidden]), a[href], input:not([disabled]):not([hidden]), select:not([disabled]):not([hidden]), textarea:not([disabled]):not([hidden]), [tabindex]:not([tabindex="-1"])';

export function isFocusableVisible(el: HTMLElement | null): el is HTMLElement {
  if (!el || !el.isConnected) return false;
  if ((el as HTMLButtonElement).disabled) return false;
  if (el.closest?.('[hidden]')) return false;
  const dlg = el.closest?.('dialog') as HTMLDialogElement | null | undefined;
  if (dlg && !dlg.open) return false;
  if (typeof getComputedStyle === 'function') {
    return el.offsetParent !== null || getComputedStyle(el).position === 'fixed';
  }
  return true;
}

export function visibleFocusables(root: Pick<DialogLike, 'querySelectorAll'>, isVisible = isFocusableVisible): HTMLElement[] {
  return Array.from(root.querySelectorAll(FOCUSABLE)).filter((el): el is HTMLElement => isVisible(el as HTMLElement));
}

interface StackEntry<T extends DialogLike> {
  el: T;
  opener: HTMLElement | null;
}

export class ModalController<T extends DialogLike = HTMLDialogElement> {
  private readonly options = new Map<T, ModalOptions>();
  private readonly stack: StackEntry<T>[] = [];
  private readonly isTouch: boolean;
  private readonly getActiveElement: () => HTMLElement | null;
  private readonly isVisible: (el: HTMLElement | null) => el is HTMLElement;

  constructor(config?: {
    isTouch?: boolean;
    getActiveElement?: () => HTMLElement | null;
    isVisible?: (el: HTMLElement | null) => el is HTMLElement;
  }) {
    this.isTouch = config?.isTouch ?? false;
    this.getActiveElement =
      config?.getActiveElement ??
      (() => (typeof document !== 'undefined' && document.activeElement instanceof HTMLElement ? document.activeElement : null));
    this.isVisible = config?.isVisible ?? isFocusableVisible;
  }

  register(el: T, opts: ModalOptions = {}): void {
    if (this.options.has(el)) {
      this.options.set(el, opts);
      return;
    }
    this.options.set(el, opts);
    el.addEventListener('cancel', (e) => {
      e.preventDefault();
      const current = this.options.get(el);
      if (current?.onCancel) current.onCancel();
      else this.close(el);
    });
    el.addEventListener('keydown', (e) => {
      const ke = e as KeyboardEvent;
      if (ke.key !== 'Tab' || this.top() !== el) return;
      const items = visibleFocusables(el, this.isVisible);
      if (!items.length) {
        ke.preventDefault();
        return;
      }
      const active = this.getActiveElement();
      const idx = active ? items.indexOf(active) : -1;
      if (items.length === 1) {
        ke.preventDefault();
        items[0].focus({ preventScroll: true });
      } else if (idx < 0) {
        ke.preventDefault();
        items[ke.shiftKey ? items.length - 1 : 0].focus({ preventScroll: true });
      } else if (!ke.shiftKey && idx === items.length - 1) {
        ke.preventDefault();
        items[0].focus({ preventScroll: true });
      } else if (ke.shiftKey && idx === 0) {
        ke.preventDefault();
        items[items.length - 1].focus({ preventScroll: true });
      }
    });
    el.addEventListener('close', () => {
      const idx = this.stack.findIndex((entry) => entry.el === el);
      if (idx >= 0) this.stack.splice(idx, 1);
    });
  }

  open(el: T, focusEl?: HTMLElement | null): void {
    const existing = this.stack.findIndex((entry) => entry.el === el);
    if (existing >= 0) {
      const [entry] = this.stack.splice(existing, 1);
      this.stack.push(entry);
    } else {
      const active = this.getActiveElement();
      const opener = active && active.tagName !== 'BODY' ? active : null;
      this.stack.push({ el, opener });
    }
    el.classList.remove('out');
    if (!el.open) el.showModal();
    if (!this.isTouch) {
      const opts = this.options.get(el);
      const preferred = focusEl ?? opts?.initialFocus?.() ?? null;
      const target = (this.isVisible(preferred) ? preferred : null) ?? visibleFocusables(el, this.isVisible)[0] ?? null;
      target?.focus({ preventScroll: true });
    }
  }

  close(el: T, restoreFocus = true): void {
    const idx = this.stack.findIndex((entry) => entry.el === el);
    if (!el.open && idx < 0) return;
    const removed = idx >= 0 ? this.stack.splice(idx, 1)[0] : null;
    el.classList.remove('out');
    if (el.open) el.close();
    if (restoreFocus && !this.isTouch) {
      const opts = this.options.get(el);
      const opener = removed?.opener ?? null;
      if (this.isVisible(opener)) {
        opener.focus({ preventScroll: true });
      } else {
        const fallback = opts?.fallbackFocus?.() ?? null;
        if (this.isVisible(fallback)) fallback.focus({ preventScroll: true });
      }
    }
  }

  isOpen(el: T): boolean {
    return Boolean(el.open);
  }

  top(): T | null {
    while (this.stack.length && !this.stack[this.stack.length - 1].el.open) {
      this.stack.pop();
    }
    return this.stack.length ? this.stack[this.stack.length - 1].el : null;
  }

  hasOpen(): boolean {
    if (this.top()) return true;
    for (const el of this.options.keys()) {
      if (el.open) return true;
    }
    return false;
  }
}
