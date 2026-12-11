// Driver aids: which the driving model gives you (shown as chips on the HUD).


/** Driver aids over the mode's own (the same fields as crates/web-sim/src/race.rs `Assists`). */
export interface Assists {
  abs: boolean;
  traction_control: boolean;
  stability_control: boolean;
  auto_shift: boolean;
  steering_aid: boolean;
}

const ALL_ON: Assists = { abs: true, traction_control: true, stability_control: true, auto_shift: true, steering_aid: true };
const ALL_OFF: Assists = { abs: false, traction_control: false, stability_control: false, auto_shift: false, steering_aid: false };

/** What each mode gives you before you change anything (crates/sim/src/mode.rs). */
export function modeAssists(mode: string): Assists {
  return { ...(mode === 'fun' ? ALL_ON : ALL_OFF) };
}
