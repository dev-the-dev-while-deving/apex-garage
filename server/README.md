# Apex Garage online server

Real-time races by link, refereed by the game's own physics. Runs on Cloudflare Workers with Durable Objects.

## How it works

- **Rooms.** `/room/<code>` is a WebSocket. Each code gets its own Durable Object, created on first use. The first
  player opens the room with their track and mode and is the host; friends join with the invite link
  (`#room=<code>`). Nicknames only, no accounts, no public matchmaking. Up to 8 players.
- **Referee.** Each player drives in their own browser in fixed 10 ms ticks and sends the packed input of every
  tick (20 messages a second, 5 ticks each). The room replays those inputs through the same Rust physics
  (`crates/online`, compiled to WebAssembly), so positions, lap times and results come from the server. Inputs that
  run ahead of the race clock are refused, so nobody can drive faster than real time. The browser checks the
  server's copy of its car against its own and warns if they ever differ.
- **Cars collide.** The room steps the cars that are keeping up together, a tick at a time once every player's
  input for that tick has arrived, and checks each pair for contact (`apex_sim::contact`). A contact gives each car a
  push (a change of position, velocity and spin). The server sends each pushed player the tick and the push; the
  browser, which runs a little ahead, winds its car back to that tick, applies the push and replays its own inputs
  since, landing exactly where the server's copy is. A player more than 3 s behind the pack is stepped alone as a
  ghost until they catch up, so one bad connection can't stall the race.
- **One race clock, cars drawn where they are now.** Browsers read the server's clock with pings (the shortest
  round trip wins), and `go` carries the start time by it, so every player's tick N happens at the same moment
  whatever their ping. Each input message also carries where the car is at its latest tick, its velocity and rate
  of turn; the room passes that on to the others at once (`src/relay.ts`), after checking it is near the referee's
  copy of that car. Browsers draw each other car carried forward to the race clock's tick now and fade small
  corrections out over a tenth of a second (`web/src/netcode.ts`); a car whose poses stop is drawn from the
  referee's snapshots instead. Before this, other cars were drawn from the referee, which waits for the slowest
  player, so everyone saw everyone else roughly half a second late. A push after a contact slides your own car to
  its new place over a moment instead of jumping. The HUD shows the round trip to the server.
- **Leaderboards.** One Durable Object per track layout keeps the 20 best referee-checked laps per mode, one per
  driver and build. Names are not verified (no accounts), times are.

## Public rooms, ratings and shared ghosts

- **Public rooms.** A room created with "list it publicly" (or switched to public by its host) reports itself to the `Lobby` object every 15 s and whenever its players or phase change. `GET /rooms?mode=` lists the open ones; `GET /match?mode=&rating=` picks the one nearest the player's rating (within 400 points, preferring rooms waiting in the lobby), or answers `{code: null}` so the browser opens a new public room.
- **Skill ratings.** Elo, extended to multi-car races (every pair of drivers counts as a head-to-head result, scaled by the field size; see `src/rank.ts`). Players are known by an id their browser makes up (`apex.pid`), or by their account once they make one (the account takes over the browser's id, so the rating comes with it). A signed-in player joins with their account token; a bare browser id that an account has claimed races unrated, so nobody can race under someone else's rating. `GET /rating?pid=` reads one. Finished races update everyone in them; drivers who didn't finish share last place.
- **Shared ghosts.** After the referee counts a player's lap, their browser may send that lap's ghost. The room checks the lap time against the laps the referee counted and the ghost's shape (`checkGhost`), and the track's `Board` keeps the three fastest per mode (one per driver and build). `GET /ghost/<track key>?mode=&i=` downloads one; `GET /board/<track key>` reads the leaderboard.

- **Classes.** Every player's car is measured here when they join (`vehicle_class`: an estimated lap of `tracks/class-reference.json` from the car's own limits, turned into an index from 100 to 999 and a class D, C, B, A, S1, S2 or X). A host can limit a room to a class and slower; faster cars watch. `/match?class=` only offers rooms the car is allowed in.

## Accounts, saves and the share hub (v0.11)

- **Accounts** (`Account`, one object per account). No email or password: the browser makes an id and a secret, and the server keeps a SHA-256 of the secret. The "sync code" (`id.secret`) signs another device in. `POST /account {id, secret, name}` makes one (5 an hour per address); `GET /account`, `POST /account/name`, `DELETE /account` (also deletes its shared builds, votes and rating). Requests carry `Authorization: Bearer <id>.<secret>`.
- **Saves** (`GET /save`, `PUT /save {rev, body}`): one saved game per account, up to 1 MB, with a revision number. A save from a device that hadn't seen the latest revision is refused (409), and the browser merges and tries again (`web/src/sync.ts`).
- **Share hub** (`Hub`, SQLite). `POST /hub {payload}` shares a build: the server rebuilds it from its stock car, the built-in parts it names and the part files it carries, through the validator and physics (`hub_check`), and measures its class and its NEDC drive-cycle fuel use itself (`sort=efficient` ranks by energy per km). Ten a day per account, thirty a day per address, and the same build is only listed once. `GET /hub?sort=top|new|downloads&class=&car=&q=&offset=&author=` lists builds (top uses a Bayesian average, so a single 5-star vote doesn't top it); `GET /hub/<id>?get=1` downloads one; `POST /hub/<id>/rate {stars}` (one vote per account, not your own, accounts over an hour old); `POST /hub/<id>/report` (hidden after three players report it); `DELETE /hub/<id>` (its author).
- **Rate limits** (`Limits`): fixed windows per address, in memory.

Deploying this version adds migration `v3` (the `Account`, `Hub` and `Limits` classes); `wrangler deploy` applies it.

## Daily challenge (v0.12)

- **One challenge a day** for everyone: a stock car, a built-in track and a mode, picked from the UTC day number by `crates/web-sim/src/daily.rs` (the browser and the server run the same code). Two clean laps from a standing start.
- **Runs are judged here** (`Daily`, SQLite). `POST /daily {day, pid, name, inputs}` sends the run's packed inputs (base64, one per 10 ms tick, at most ten minutes). The referee replays them from the grid (`RunJudge`) and keeps the time that gives, never a time the browser claims; a lap off the track or a reset refuses the run. Each player keeps their best per day. Runs are taken for today, and for yesterday's in the first hour after midnight. 30 runs an hour per address. A browser id an account has claimed needs that account's token.
- `GET /daily?day=&pid=` gives the challenge (without the car and track files), the top 20, the number of entries and the player's own place. Boards are kept 30 days; deleting an account deletes its runs.
- Runs are judged a slice at a time (see below), so `POST /daily` answers a ticket: `GET /run?ticket=` says how far the check has got, then the time and place.

## Weekly event and friends

- **One event a week** (Monday to Sunday, UTC): a stock car on one of the real circuits, one clean standing-start lap, picked from the week number by `crates/web-sim/src/daily.rs` `weekly` (every circuit comes round once in eight weeks, never two weeks running). `GET /weekly?week=&pid=&friends=A,B` gives the event, the top 50, the player's place and their friends' times; `POST /weekly {week, pid, name, inputs, claim}` queues a run.
- **Friends** are known by a friend code: eight letters and digits from a SHA-256 of the player id (`friendCode`; the browser works out the same in `web/src/friends.ts`). Sharing it never shares the id, which signs runs for a browser with no account. Friends lists stay in the browser (and the synced save); an invite link `#friend=CODE.NAME` adds one.
- **Friend ghosts.** The best run of each player each week is kept with its inputs. `GET /weekly/ghost?week=&code=` gives them, and the browser replays them through the same physics into a ghost (`event_ghost`), so a ghost can't be faked any more than a time. Eight weeks are kept.

## Judging on the free plan

Replaying a run costs about 0.4 ms of CPU per 10 ms tick in WebAssembly (a 2.5-minute lap is some 6 s of CPU), and the free Workers plan allows about 10 ms of CPU per request. So the `Daily` object judges queued runs a slice at a time on its alarm: `JUDGE_TICKS` ticks per alarm (25), at most `JUDGE_ALARMS_PER_DAY` alarms a day (40,000, leaving most of the free plan's 100,000 Durable Object requests a day to the race rooms); past that, runs wait for the next UTC day. The browser has already timed the run itself and sends that as `claim`: a run that can't beat the player's best isn't replayed. The kept time is always the server's replay. On the paid plan, set `JUDGE_TICKS = "60000"` in `wrangler.toml` and each run is judged in one alarm.

Deploying this version adds migration `v4` (the `Daily` class).

`npm test` runs the rating, matchmaking, ghost, account, hub and daily checks.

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
racing for an hour is about 3,800 requests (inputs 20 times a second plus a ping every 2 s). Messages the
server sends are free. A room stays awake while anyone is connected (128 MB, so about
28 hours of open rooms a day). The referee's WebAssembly is about 300 KB compressed, well under the 3 MB limit. If
usage grows past that, the Workers Paid plan is $5 a month with much higher allowances.
