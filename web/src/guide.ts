// The first drives' controls guide: a small card on the road that says how to drive, in the words of whatever the
// player is holding (keyboard, gamepad or touch), and the goal. It shows on a player's first few runs and leaves once
// they are under way. Pure logic here, so tests and the page agree.

export type Device = 'keyboard' | 'gamepad' | 'touch';

/// How many runs show the guide.
export const GUIDE_RUNS = 3;
/// The guide stays at least this long, s, so it can be read.
export const GUIDE_MIN_S = 7;
/// It leaves once the car has gone this far, m (and the minimum time has passed)...
export const GUIDE_DIST_M = 250;
/// ...or after this long whatever happens, s.
export const GUIDE_MAX_S = 22;

/// Whether a run should show the guide, given how many runs already showed it.
export function guideDue(shownRuns: number): boolean {
  return !(shownRuns >= GUIDE_RUNS);
}

/// Whether the guide should still be up, `t` seconds into the run with the car `metres` down the road.
export function guideUp(t: number, metres: number): boolean {
  if (t >= GUIDE_MAX_S) return false;
  if (t < GUIDE_MIN_S) return true;
  return metres < GUIDE_DIST_M;
}

/// The device to explain: touch controls when they are on screen, a gamepad when one is plugged in, else keys.
export function deviceFor(touchOn: boolean, padConnected: boolean): Device {
  if (touchOn) return 'touch';
  if (padConnected) return 'gamepad';
  return 'keyboard';
}

/// The guide's rows: what to do, and the key or button for it.
export function guideRows(device: Device, touchSteer: 'slide' | 'tilt' | 'buttons' = 'slide'): [string, string][] {
  switch (device) {
    case 'touch': {
      const steer = touchSteer === 'tilt' ? 'TILT THE PHONE' : touchSteer === 'buttons' ? '◀ ▶ ON THE LEFT' : 'SLIDE ON THE LEFT';
      return [['GO', 'HOLD GAS'], ['SLOW', 'HOLD BRK'], ['STEER', steer], ['PAUSE', 'II TOP RIGHT']];
    }
    case 'gamepad':
      return [['GO', 'RIGHT TRIGGER'], ['SLOW', 'LEFT TRIGGER'], ['STEER', 'LEFT STICK'], ['PAUSE', 'START']];
    default:
      return [['GO', 'W / ↑'], ['SLOW', 'S / ↓'], ['STEER', 'A D / ← →'], ['BACK ON THE ROAD', 'R'], ['PAUSE', 'ESC']];
  }
}

/// The one line that says what the drive is for.
export const GUIDE_GOAL = 'Drive through the night to sunrise. How far can you go?';
