import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ModalController, type DialogLike } from '../src/modal.ts';

class FakeButton {
  readonly id: string;
  tagName = 'BUTTON';
  isConnected = true;
  disabled = false;
  hidden = false;
  focused = false;
  constructor(id: string) {
    this.id = id;
  }
  focus() {
    this.focused = true;
  }
  closest(sel: string) {
    if (sel === '[hidden]' && this.hidden) return this;
    return null;
  }
}

class FakeDialog implements DialogLike {
  readonly id: string;
  readonly focusables: FakeButton[];
  open = false;
  showModalCalls = 0;
  closeCalls = 0;
  readonly removedClasses: string[] = [];
  private readonly listeners = new Map<string, ((e: Event) => void)[]>();
  readonly classList = {
    remove: (...tokens: string[]) => {
      this.removedClasses.push(...tokens);
    },
  };

  constructor(id: string, focusables: FakeButton[] = []) {
    this.id = id;
    this.focusables = focusables;
  }

  showModal() {
    this.showModalCalls++;
    this.open = true;
  }

  close() {
    this.closeCalls++;
    this.open = false;
    this.dispatch('close');
  }

  addEventListener(type: string, listener: (e: Event) => void) {
    const list = this.listeners.get(type) ?? [];
    list.push(listener);
    this.listeners.set(type, list);
  }

  dispatch(type: string, extra: Record<string, unknown> = {}) {
    let defaultPrevented = false;
    const evt = {
      ...extra,
      preventDefault() {
        defaultPrevented = true;
      },
      get defaultPrevented() {
        return defaultPrevented;
      },
    } as unknown as Event;
    for (const fn of this.listeners.get(type) ?? []) fn(evt);
    return evt;
  }

  querySelectorAll() {
    return this.focusables as unknown as ArrayLike<Element>;
  }
}

function makeController(activeRef: { current: FakeButton | null }, isTouch = false) {
  return new ModalController<FakeDialog>({
    isTouch,
    getActiveElement: () => activeRef.current as unknown as HTMLElement | null,
    isVisible: (el): el is HTMLElement => {
      const b = el as unknown as FakeButton | null;
      return Boolean(b && b.isConnected && !b.disabled && !b.hidden);
    },
  });
}

test('open calls showModal, focuses preferred control, and close restores opener', () => {
  const opener = new FakeButton('pause-btn');
  const resume = new FakeButton('resume');
  const quit = new FakeButton('quit');
  const pause = new FakeDialog('pause', [resume, quit]);
  const active = { current: opener };
  const modals = makeController(active);
  modals.register(pause);

  modals.open(pause, resume as unknown as HTMLElement);
  assert.equal(pause.open, true);
  assert.equal(pause.showModalCalls, 1);
  assert.equal(modals.isOpen(pause), true);
  assert.equal(modals.hasOpen(), true);
  assert.equal(modals.top(), pause);
  assert.equal(resume.focused, true);

  opener.focused = false;
  modals.close(pause, true);
  assert.equal(pause.open, false);
  assert.equal(pause.closeCalls, 1);
  assert.equal(modals.hasOpen(), false);
  assert.equal(modals.top(), null);
  assert.equal(opener.focused, true);
});

test('cancel event prevents native close and invokes domain onCancel handler', () => {
  const closeBtn = new FakeButton('explorer-close');
  const explorer = new FakeDialog('explorer', [closeBtn]);
  const active = { current: new FakeButton('film-btn') };
  const modals = makeController(active);
  let cancelled = 0;

  modals.register(explorer, {
    onCancel: () => {
      cancelled++;
      modals.close(explorer, true);
    },
  });

  modals.open(explorer);
  assert.equal(closeBtn.focused, true);

  const evt = explorer.dispatch('cancel');
  assert.equal(evt.defaultPrevented, true);
  assert.equal(cancelled, 1);
  assert.equal(explorer.open, false);
  assert.equal(active.current.focused, true);
});

test('close falls back to fallbackFocus when opener is missing or hidden', () => {
  const takeBtn = new FakeButton('photo-take');
  const saveBtn = new FakeButton('photo-save');
  const card = new FakeDialog('photo-card', [saveBtn]);
  const active = { current: null };
  const modals = makeController(active);

  modals.register(card, {
    initialFocus: () => saveBtn as unknown as HTMLElement,
    fallbackFocus: () => takeBtn as unknown as HTMLElement,
  });

  modals.open(card);
  assert.equal(saveBtn.focused, true);

  modals.close(card, true);
  assert.equal(card.open, false);
  assert.equal(takeBtn.focused, true);
});

test('nested transitions (#dawn -> #garage -> #dawn) track top dialog cleanly', () => {
  const dawnBtn = new FakeButton('to-garage');
  const garageBtn = new FakeButton('garage-drive');
  const dawn = new FakeDialog('dawn', [dawnBtn]);
  const garage = new FakeDialog('garage', [garageBtn]);
  const active = { current: null };
  const modals = makeController(active);

  modals.register(dawn);
  modals.register(garage, {
    onCancel: () => {
      modals.close(garage, false);
      modals.open(dawn, dawnBtn as unknown as HTMLElement);
    },
  });

  modals.open(dawn, dawnBtn as unknown as HTMLElement);
  assert.equal(modals.top(), dawn);

  modals.close(dawn, false);
  modals.open(garage, garageBtn as unknown as HTMLElement);
  assert.equal(dawn.open, false);
  assert.equal(garage.open, true);
  assert.equal(modals.top(), garage);

  garage.dispatch('cancel');
  assert.equal(garage.open, false);
  assert.equal(dawn.open, true);
  assert.equal(modals.top(), dawn);
});

test('touch devices skip programmatic focus entry and restoration', () => {
  const opener = new FakeButton('pause-btn');
  const resume = new FakeButton('resume');
  const pause = new FakeDialog('pause', [resume]);
  const active = { current: opener };
  const modals = makeController(active, true);
  modals.register(pause);

  modals.open(pause, resume as unknown as HTMLElement);
  assert.equal(resume.focused, false);

  modals.close(pause, true);
  assert.equal(opener.focused, false);
});

test('closing an already closed dialog is an idempotent no-op', () => {
  const fallback = new FakeButton('pause-btn');
  const album = new FakeDialog('album', [new FakeButton('album-close')]);
  const modals = makeController({ current: null });
  modals.register(album, { fallbackFocus: () => fallback as unknown as HTMLElement });

  modals.close(album, true);
  assert.equal(album.closeCalls, 0);
  assert.equal(fallback.focused, false);
});

test('Tab and Shift+Tab wrap at dialog boundaries and stay trapped in single-button dialogs', () => {
  const first = new FakeButton('save');
  const last = new FakeButton('close');
  const card = new FakeDialog('photo-card', [first, last]);
  const active = { current: last };
  const modals = makeController(active);
  modals.register(card);
  modals.open(card, first as unknown as HTMLElement);

  // Tab from last wraps to first
  first.focused = false;
  active.current = last;
  const tabEvt = card.dispatch('keydown', { key: 'Tab', shiftKey: false });
  assert.equal(tabEvt.defaultPrevented, true);
  assert.equal(first.focused, true);

  // Shift+Tab from first wraps to last
  last.focused = false;
  active.current = first;
  const shiftTabEvt = card.dispatch('keydown', { key: 'Tab', shiftKey: true });
  assert.equal(shiftTabEvt.defaultPrevented, true);
  assert.equal(last.focused, true);

  // Single-button dialog traps Tab on itself
  const only = new FakeButton('explorer-close');
  const explorer = new FakeDialog('explorer', [only]);
  modals.register(explorer);
  modals.open(explorer);
  only.focused = false;
  active.current = only;
  const singleEvt = explorer.dispatch('keydown', { key: 'Tab', shiftKey: false });
  assert.equal(singleEvt.defaultPrevented, true);
  assert.equal(only.focused, true);
});
