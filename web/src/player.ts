// The music player on the drive screen (top right): what is playing, play/pause, back, next, a station picker,
// and the songs coming up, any of which can be clicked to play it now. It only draws and reports clicks: main.ts
// connects it to the live radio (live-radio.ts) or your own songs (own-music.ts).

/// Places in a play order of `len` songs that come after `at`, at most `n` of them, wrapping round, never `at`.
export function upcoming(at: number, len: number, n: number): number[] {
  if (len <= 0 || n <= 0) return [];
  // Nothing playing yet: the first song is up next too.
  if (at < 0) return Array.from({ length: Math.min(n, len) }, (_, k) => k);
  const out: number[] = [];
  for (let k = 1; k <= Math.min(n, len - 1); k++) out.push((at + k) % len);
  return out;
}

export interface PlayerSong { readonly at: number; readonly title: string; readonly sub: string }

export interface PlayerView {
  /// What the station picker shows ('' for none), and its choices.
  readonly choice: string;
  readonly choices: readonly { id: string; name: string }[];
  readonly title: string;
  readonly sub: string;
  /// Where the song's title links to ('' for no link).
  readonly link: string;
  readonly playing: boolean;
  readonly queue: readonly PlayerSong[];
}

export interface PlayerActions {
  toggle(): void;
  next(): void;
  prev(): void;
  pick(at: number): void;
  choose(id: string): void;
}

const ICON = {
  prev: '<rect x="1" y="1" width="1" height="6"/><rect x="5" y="1" width="1" height="6"/><rect x="4" y="2" width="1" height="4"/><rect x="3" y="3" width="1" height="2"/>',
  play: '<g class="ic-play"><rect x="2" y="1" width="1" height="6"/><rect x="3" y="2" width="1" height="4"/><rect x="4" y="3" width="1" height="2"/></g><g class="ic-pause"><rect x="2" y="1" width="1" height="6"/><rect x="5" y="1" width="1" height="6"/></g>',
  next: '<rect x="2" y="1" width="1" height="6"/><rect x="3" y="2" width="1" height="4"/><rect x="4" y="3" width="1" height="2"/><rect x="6" y="1" width="1" height="6"/>',
  music: '<rect x="3" y="1" width="4" height="1"/><rect x="6" y="1" width="1" height="5"/><rect x="3" y="1" width="1" height="5"/><rect x="1" y="5" width="3" height="2"/><rect x="5" y="5" width="2" height="2"/>',
  list: '<rect x="1" y="1" width="6" height="1"/><rect x="1" y="3" width="6" height="1"/><rect x="1" y="5" width="6" height="1"/><rect x="1" y="7" width="4" height="1"/>',
};

function button(name: keyof typeof ICON, label: string, title: string): HTMLButtonElement {
  const b = document.createElement('button');
  b.className = 'tape-btn';
  b.dataset.pl = name;
  b.setAttribute('aria-label', label);
  b.title = title;
  b.innerHTML = `<svg viewBox="0 0 8 8" width="16" height="16" shape-rendering="crispEdges" aria-hidden="true" fill="currentColor">${ICON[name]}</svg>`;
  return b;
}

export class MusicPanel {
  private root: HTMLElement;
  private select: HTMLSelectElement;
  private title: HTMLAnchorElement;
  private sub: HTMLElement;
  private list: HTMLOListElement;
  private listBtn: HTMLButtonElement;
  private shown = '';
  private choicesShown = '';

  constructor(root: HTMLElement, act: PlayerActions) {
    this.root = root;
    // It starts folded to one small note button (and the song's name while one plays); a click unfolds it.
    root.classList.add('player', 'min');
    root.setAttribute('role', 'group');
    root.setAttribute('aria-label', 'Music player');
    root.dataset.state = 'stop';
    root.innerHTML = '';
    this.select = document.createElement('select');
    this.select.className = 'player-pick';
    this.select.setAttribute('aria-label', 'Music source');
    this.select.onchange = () => { act.choose(this.select.value); this.select.blur(); };
    this.title = document.createElement('a');
    this.title.className = 'tape-title player-title';
    this.title.target = '_blank';
    this.title.rel = 'noopener';
    this.title.setAttribute('aria-live', 'polite');
    this.sub = document.createElement('span');
    this.sub.className = 'tape-credit';
    const row = document.createElement('div');
    row.className = 'row gap-6';
    const prev = button('prev', 'Previous song', 'Previous song');
    const play = button('play', 'Play music', 'Play / pause (N)');
    const next = button('next', 'Next song', 'Next song (M)');
    this.listBtn = button('list', 'Show the songs coming up', 'Up next (L)');
    this.listBtn.setAttribute('aria-expanded', 'false');
    prev.onclick = () => act.prev();
    play.onclick = () => act.toggle();
    next.onclick = () => act.next();
    this.listBtn.onclick = () => this.toggleList();
    row.append(prev, play, next, this.listBtn);
    this.list = document.createElement('ol');
    this.list.className = 'player-queue';
    this.list.hidden = true;
    this.list.setAttribute('aria-label', 'Up next');
    this.list.onclick = (e) => {
      const li = (e.target as HTMLElement).closest<HTMLElement>('[data-at]');
      if (li) act.pick(Number(li.dataset.at));
    };
    const fold = button('music', 'Music', 'Music');
    fold.classList.add('pl-fold');
    fold.setAttribute('aria-expanded', 'false');
    fold.onclick = () => {
      const open = root.classList.toggle('min') === false;
      fold.setAttribute('aria-expanded', String(open));
      if (!open) this.toggleList(false);
    };
    const head = document.createElement('div');
    head.className = 'pl-head';
    head.append(fold, this.title);
    root.append(head, this.select, this.sub, row, this.list);
  }

  /// Show or hide the songs coming up.
  toggleList(open = this.list.hidden === true) {
    this.list.hidden = !open;
    this.listBtn.setAttribute('aria-expanded', String(open));
    this.root.classList.toggle('open', open);
    if (open) this.root.classList.remove('min');
  }

  render(v: PlayerView) {
    const key = JSON.stringify(v);
    if (key === this.shown) return;
    this.shown = key;
    const choices = JSON.stringify(v.choices);
    if (choices !== this.choicesShown) {
      this.choicesShown = choices;
      this.select.innerHTML = '';
      for (const c of v.choices) {
        const o = document.createElement('option');
        o.value = c.id;
        o.textContent = c.name;
        this.select.appendChild(o);
      }
    }
    this.select.value = v.choice;
    this.root.dataset.state = v.playing ? 'play' : 'stop';
    this.title.textContent = v.title;
    if (v.link) this.title.href = v.link;
    else this.title.removeAttribute('href');
    this.sub.textContent = v.sub;
    this.root.querySelector('[data-pl="play"]')?.setAttribute('aria-label', v.playing ? 'Pause music' : 'Play music');
    this.list.innerHTML = '';
    if (!v.queue.length) {
      const li = document.createElement('li');
      li.className = 'player-empty';
      li.textContent = 'NOTHING QUEUED';
      this.list.appendChild(li);
    }
    for (const s of v.queue) {
      const li = document.createElement('li');
      const b = document.createElement('button');
      b.dataset.at = String(s.at);
      b.title = 'Play this now';
      const t = document.createElement('span');
      t.textContent = s.title;
      const a = document.createElement('small');
      a.textContent = s.sub;
      b.append(t, a);
      li.appendChild(b);
      this.list.appendChild(li);
    }
  }
}
