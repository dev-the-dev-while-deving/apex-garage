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

1. Open any AI chat (Claude, ChatGPT, Gemini, a local model, ...).
2. Paste the whole of `AI-INSTRUCTIONS.md`, and attach or paste `examples/` files close to what you want.
3. Describe the part: "a turbocharged 2.5 L flat-four", "softer road coilovers", "a 7-speed dual-clutch".
4. Save the JSON it gives you as `my-part.json`.
5. In the game, open **GARAGE**, choose **IMPORT PART** and pick the file.

The game checks the file with the same validator the built-in parts pass. You'll see a report: errors (the part
is rejected, with the field and the reason) and warnings (accepted, but unusual for a road car). Paste errors back
into the AI chat and ask it to fix them. An accepted part goes on the car straight away so you can compare it,
before and after, against what is fitted; press **FIT PARTS** to keep it. Imported parts are kept in your browser.

## Make a part by hand

Copy the example closest to what you want, change the `id` (lowercase letters, digits and dashes), the `name`
and `description`, then change the values. For every value you change, update its provenance: `src` with a
source id you list in `sources`, or `est` with how you arrived at the number.

## Checking a part on your own computer

With the game's source code: `cargo run -p apex-spec --bin apex-validate -- my-part.json`.
