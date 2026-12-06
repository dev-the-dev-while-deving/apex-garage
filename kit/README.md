# Apex Garage part kit

Everything you need to design a part for Apex Garage, by hand or with any AI tool, and import it into the game.

A **part** is one component of a car (an engine, an exhaust, tyres for one axle, suspension for one axle, ...) as
a small JSON file. When you fit it in the garage, it replaces the car's component in that slot, and the physics
drives with your numbers. Every number has to say where it comes from: a published source, a measurement, or an
estimate with its reasoning.

## What's in the kit

| File | What it is |
| --- | --- |
| `README.md` | This file. |
| `AI-INSTRUCTIONS.md` | Instructions written for an AI tool. Paste it into the chat, then describe the part you want. |
| `spec-format.md` | The full file format: slots, fields and provenance. |
| `RANGES.md` | Every number the validator checks, with the range it accepts and the range usual for road cars. |
| `part.schema.json` | JSON Schema for part files, for editors and tools that check structure. |
| `examples/` | Every part built into the game, one or more for every slot, with the working shown in each `est` note. |
| `reference/mx5-nd2.json` | The standard car, the Mazda MX-5 (ND2). Each part replaces one of its components. |

## Make a part with an AI tool

The quick way, all in the game:

1. Open **GARAGE**, then **UPGRADES**. Under **DESIGN A PART WITH ANY AI**, say what you want ("a turbocharged
   2.5 L flat-four", "softer road coilovers", "a 7-speed dual-clutch") and press **COPY AI PROMPT**. The prompt
   holds `AI-INSTRUCTIONS.md`, `RANGES.md` and the file of the car you are looking at.
2. Paste it into any AI chat (Claude, ChatGPT, Gemini, a local model, ...).
3. Copy the AI's whole answer, paste it into **PASTE THE AI'S ANSWER** and press **CHECK AND ADD**. The game finds
   the JSON in the answer by itself.

Or with the files: paste `AI-INSTRUCTIONS.md` into the chat yourself, save the JSON it gives you as
`my-part.json`, and choose **IMPORT FILE**.

The game checks every part in three stages:

1. **Format**: the file reads as an `apex-part/0.2` part.
2. **Physical limits**: the same validator the built-in parts pass, with every range in `RANGES.md` and every
   value's provenance. Errors reject the part (with the field and the reason); warnings mean unusual for a road
   car.
3. **Test drive**: the robot driver drives your car with the part (a standing start, a stop from 100 km/h and a
   steady corner) and the physics must still hold: every figure finite, the energy books closing, and nothing a
   car can't do (0-100 km/h under 1.2 s, over 450 km/h, a stop under 15 m, over 6 g). You see 0-100, top speed,
   braking and cornering before and after.

Paste errors back into the AI chat and ask it to fix them. An accepted part goes on the car straight away so you
can compare it against what is fitted; press **FIT PARTS** to keep it. Your parts are kept in your browser.

**Where your parts count.** They work in every offline mode (quick race, career, endless, free roam, time trial)
and online in unrated rooms: a car with any of your own parts races without a rating, and its laps and ghosts stay
off the online leaderboards. Builds with your parts can be shared on the hub and rated, but are kept off its
MOST EFFICIENT board.

## Make a part by hand

Copy the example closest to what you want, change the `id` (lowercase letters, digits and dashes), the `name`
and `description`, then change the values. For every value you change, update its provenance: `src` with a
source id you list in `sources`, or `est` with how you arrived at the number.

## Checking a part on your own computer

With the game's source code: `cargo run -p apex-spec --bin apex-validate -- my-part.json`.
