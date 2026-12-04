# Apex Garage online server

Real-time races by link, refereed by the game's own physics. Runs on Cloudflare Workers with Durable Objects.

## How it works

- **Rooms.** `/room/<code>` is a WebSocket. Each code gets its own Durable Object, created on first use. The first
  player opens the room with their track and mode and is the host; friends join with the invite link
  (`#room=<code>`). Nicknames only, no accounts, no public matchmaking. Up to 8 players.
- **Referee.** Each player drives in their own browser in fixed 10 ms ticks and sends the packed input of every
  tick (10 messages a second). The room replays those inputs through the same Rust physics
  (`crates/online`, compiled to WebAssembly), so positions, lap times and results come from the server. Inputs that
  run ahead of the race clock are refused, so nobody can drive faster than real time. The browser checks the
  server's copy of its car against its own and warns if they ever differ.
- **Cars pass through each other** like ghosts. That keeps each player's run independent and exactly replayable.
  Collisions would need the server to simulate everyone together; a later step if wanted.
- **Leaderboards.** One Durable Object per track layout keeps the 20 best referee-checked laps per mode, one per
  driver and build. Names are not verified (no accounts), times are.

## Running it

```sh
cd server
npm ci
npm run build          # builds crates/online to pkg/ (needs the Rust wasm target and wasm-bindgen, see web/)
npx wrangler dev       # local server on http://localhost:8787
```

Open the game with `?server=http://localhost:8787` to use a local server.

## Deploying

GitHub Actions deploys it (`.github/workflows/deploy-server.yml`) whenever `main` changes the server or the
physics, once the repository has a `CLOUDFLARE_API_TOKEN` secret: a Cloudflare API token made from the
"Edit Cloudflare Workers" template. It can also be run by hand from the Actions tab. The address is
`https://apex-garage-online.<your workers.dev subdomain>.workers.dev`.

By hand instead:

```sh
npx wrangler login     # once, with the Cloudflare account
npm run deploy         # prints the address, e.g. https://apex-garage-online.<account>.workers.dev
```

Then set `APEX_SERVER` to that address in the Vercel project's environment variables and redeploy the game. Without
it the ONLINE screen says online racing is not set up.

## Cost

Everything fits the Workers Free plan for a group of friends. Durable Objects on the free plan allow 100,000
requests and 13,000 GB-s of run time a day. Incoming WebSocket messages count 20 to a request, so one player
racing for an hour is about 1,800 requests. A room stays awake while anyone is connected (128 MB, so about
28 hours of open rooms a day). The referee's WebAssembly is about 300 KB compressed, well under the 3 MB limit. If
usage grows past that, the Workers Paid plan is $5 a month with much higher allowances.
