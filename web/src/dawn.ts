// The dawn card: at sunrise the night is added up from the car's own energy books (crates/sim/src/energy.rs),
// and turned into one "think like an engineer" lesson: a goal, one change to try tomorrow night, what dawn will
// measure, and, the next morning, a judgement of whether it worked and what it cost. Every lesson ends on the
// real world, not the game. Pure functions, so the page and the tests agree.

/// A night's energy books, MJ (distance in km), as the physics sends them in its state (session.rs s[68..78]).
export interface NightBooks {
  fuel: number;
  /// Work the crankshaft put out (before engine braking takes some back).
  crank: number;
  drag: number;
  rolling: number;
  brakes: number;
  tyres: number;
  drivetrain: number;
  engineBraking: number;
  /// Dampers, the body scraping the ground, aero lift.
  other: number;
  km: number;
  /// Hybrid: energy caught under braking, and energy the motor gave the crank (0 without one).
  harvest?: number;
  electric?: number;
}

export function booksFromState(s: ArrayLike<number>, at = 68): NightBooks {
  return {
    fuel: s[at], crank: s[at + 1], drag: s[at + 2], rolling: s[at + 3], brakes: s[at + 4], tyres: s[at + 5],
    drivetrain: s[at + 6], engineBraking: s[at + 7], other: s[at + 8], km: s[at + 9],
    harvest: s[at + 10] ?? 0, electric: s[at + 11] ?? 0,
  };
}

/// One slice of where the fuel's energy went.
export interface Slice { readonly key: string; readonly label: string; readonly mj: number; readonly share: number }

/// Where the fuel's energy went, biggest first, shares of the whole (they add up to 1). Energy the hills gave
/// back is not a slice; energy still in the car at sunrise (speed, height) is.
export function whereItWent(b: NightBooks): Slice[] {
  const parts: [string, string, number][] = [
    ['engine', 'ENGINE HEAT', b.fuel - b.crank],
    ['drag', 'AIR', b.drag],
    ['brakes', 'BRAKES', b.brakes],
    ['tyres', 'TYRES SLIDING', b.tyres],
    ['rolling', 'ROLLING', b.rolling],
    ['drivetrain', 'GEARBOX', b.drivetrain],
    ['engineBraking', 'ENGINE BRAKING', b.engineBraking],
    ['other', 'SUSPENSION', b.other],
  ];
  const lost = b.drag + b.brakes + b.tyres + b.rolling + b.drivetrain + b.engineBraking + b.other;
  parts.push(['kept', 'SPEED AND HEIGHT LEFT', b.crank - lost]);
  const kept = parts.filter((p) => p[2] > 0);
  const total = kept.reduce((t, p) => t + p[2], 0);
  if (total <= 0) return [];
  return kept.map(([key, label, mj]) => ({ key, label, mj, share: mj / total })).sort((a, b) => b.mj - a.mj);
}

/// The topics a lesson can be about: the losses a driver can change.
export type Topic = 'drag' | 'brakes' | 'tyres';
const TOPICS: readonly Topic[] = ['drag', 'brakes', 'tyres'];

/// Share of the wheels' work (what the crank put out) that went to `topic`.
export function topicShare(b: NightBooks, topic: Topic): number {
  return b.crank > 0 ? Math.max(0, b[topic]) / b.crank : 0;
}

/// What dawn remembers of a night, to judge the next one.
export interface NightMemory { readonly topic: Topic; readonly share: number; readonly kmh: number }

export interface Judgement { readonly worked: boolean; readonly text: string }

/// Did last night's experiment work, and what did it cost?
export function judge(last: NightMemory, share: number, kmh: number): Judgement {
  const was = Math.round(last.share * 100);
  const now = Math.round(share * 100);
  const head = `${TOPIC_NAME[last.topic]}: ${was}% LAST NIGHT, ${now}% TONIGHT.`;
  if (was - now < 2) {
    return { worked: false, text: `${head} No change yet. Try the same experiment again, more deliberately: change that one thing and nothing else.` };
  }
  const slower = last.kmh > 0 ? 1 - kmh / last.kmh : 0;
  if (slower > 0.03) {
    return { worked: true, text: `${head} It worked, but you averaged ${Math.round(slower * 100)}% slower. Engineers call that a trade-off: was the energy worth the time?` };
  }
  return { worked: true, text: `${head} It worked, and it cost you no pace. That is a real engineering win.` };
}

/// Tonight's topic: the same as last night's until the experiment works (that is the loop: change, measure,
/// judge), then the biggest of the others.
export function pickTopic(b: NightBooks, last: NightMemory | null, worked: boolean): Topic {
  const pool = last && worked ? TOPICS.filter((t) => t !== last.topic) : last ? [last.topic] : TOPICS;
  return pool.reduce((best, t) => (topicShare(b, t) > topicShare(b, best) ? t : best), pool[0]);
}

const TOPIC_NAME: Record<Topic, string> = { drag: 'AIR', brakes: 'BRAKES', tyres: 'TYRES SLIDING' };
const TOPIC_PHRASE: Record<Topic, string> = { drag: "the air's", brakes: "the brakes'", tyres: "the sliding tyres'" };

/// Energy to bring a litre of water from 20 °C to the boil, MJ (4.19 kJ/kg K × 80 K).
export const BOIL_MJ_PER_L = 0.335;
/// A typical electric car on mixed roads, km per kWh (about 17 kWh per 100 km).
export const EV_KM_PER_KWH = 6;

export interface Lesson {
  readonly topic: Topic;
  readonly title: string;
  readonly fact: string;
  readonly change: string;
  readonly measure: string;
  readonly world: string;
}

export function lesson(topic: Topic, b: NightBooks): Lesson {
  const pct = Math.round(topicShare(b, topic) * 100);
  const measure = `Next sunrise, dawn compares ${TOPIC_PHRASE[topic]} share and your average speed.`;
  switch (topic) {
    case 'drag':
      return {
        topic, measure,
        title: 'THE AIR WAS YOUR BIGGEST LOAD',
        fact: `Pushing air aside took ${pct}% of the work your wheels did. Drag grows with the square of speed, so a kilometre at 240 km/h costs four times the energy of one at 120.`,
        change: 'Tomorrow night, tuck in behind traffic for the slipstream, or lift 30 km/h earlier on long straights.',
        world: 'Lorries, cyclists and airliners fight the same square law. That is why lorries convoy, cyclists ride in a pack and airliners cruise high, where the air is thin.',
      };
    case 'brakes':
      return {
        topic, measure,
        title: 'YOUR BRAKES TURNED SPEED INTO HEAT',
        fact: `The brakes took ${pct}% of your wheels' work: ${b.brakes.toFixed(0)} MJ, enough heat to bring ${Math.round(b.brakes / BOIL_MJ_PER_L)} litres of water to the boil.`,
        change: 'Tomorrow night, look further ahead and lift off before corners, so the brakes have less speed to burn.',
        world: 'Electric cars, trains and the F1 car\'s hybrid catch braking energy in a battery instead of throwing it away as heat. Where else around you is energy thrown away as heat?',
      };
    case 'tyres':
      return {
        topic, measure,
        title: 'YOUR TYRES SLID MORE THAN THEY HAD TO',
        fact: `Sliding tyres took ${pct}% of your wheels' work. A tyre grips best just before it slides; past that point it grips less and turns speed into heat and rubber dust.`,
        change: 'Tomorrow night, squeeze the throttle and unwind the steering instead of stabbing at them.',
        world: 'ABS and traction control exist to hold tyres right at that peak. Engineers call it the slip curve, and the same curve decides how a running shoe grips a track.',
      };
  }
}

/// The engine line: how much of the fuel became work, against real engines.
export function engineLine(b: NightBooks): string {
  const eff = b.fuel > 0 ? Math.round((b.crank / b.fuel) * 100) : 0;
  return `Only ${eff}% of the fuel's energy turned the crank; the rest left as heat through the radiators and exhaust. A modern F1 power unit turns about half its fuel into work, a road petrol engine about a third at best.`;
}

/// The hybrid line: what the MGU-K caught and gave back, or '' for a car without one.
export function hybridLine(b: NightBooks): string {
  const caught = b.harvest ?? 0;
  const gave = b.electric ?? 0;
  if (gave < 0.05 && caught < 0.05) return '';
  const share = b.brakes + caught > 0 ? Math.round((caught / (b.brakes + caught)) * 100) : 0;
  return `The MGU-K caught ${caught.toFixed(1)} MJ under braking, ${share}% of the stopping the brakes would otherwise have turned into heat, and gave ${gave.toFixed(1)} MJ back to the wheels. An electric car's regenerative braking does the same on your street, and lifts and buses use the trick too.`;
}

/// The fuel line: the night's fuel in real-world terms.
export function fuelLine(b: NightBooks, litres: number): string {
  const kwh = b.fuel / 3.6;
  return `The night burned ${litres.toFixed(1)} L of fuel, ${Math.round(kwh)} kWh. A typical electric car would go about ${Math.round(kwh * EV_KM_PER_KWH)} km on that energy; you went ${b.km.toFixed(1)} km.`;
}

/// Everything the dawn card shows.
export interface DawnCard {
  readonly night: number;
  readonly km: number;
  readonly kmh: number;
  readonly litres: number;
  readonly slices: Slice[];
  readonly judgement: Judgement | null;
  readonly lesson: Lesson;
  readonly engine: string;
  /// The hybrid line ('' without one).
  readonly hybrid: string;
  readonly fuel: string;
  /// What to remember for the next sunrise.
  readonly memory: NightMemory;
}

/// Add the night up. `minutes` is how long it was driven, `litres` the fuel burned, `night` which night this is
/// (1 for the first), `last` what the previous dawn remembered.
export function dawnCard(b: NightBooks, litres: number, minutes: number, night: number, last: NightMemory | null): DawnCard {
  const kmh = minutes > 0 ? b.km / (minutes / 60) : 0;
  const judgement = last ? judge(last, topicShare(b, last.topic), kmh) : null;
  const topic = pickTopic(b, last, judgement?.worked ?? false);
  return {
    night, km: b.km, kmh, litres,
    slices: whereItWent(b),
    judgement,
    lesson: lesson(topic, b),
    engine: engineLine(b),
    hybrid: hybridLine(b),
    fuel: fuelLine(b, litres),
    memory: { topic, share: topicShare(b, topic), kmh },
  };
}

/// A stored memory, if it is one.
export function readMemory(v: unknown): NightMemory | null {
  if (!v || typeof v !== 'object') return null;
  const m = v as Record<string, unknown>;
  if (!TOPICS.includes(m.topic as Topic) || typeof m.share !== 'number' || typeof m.kmh !== 'number') return null;
  return { topic: m.topic as Topic, share: m.share, kmh: m.kmh };
}
