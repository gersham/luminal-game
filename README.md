# Luminal

Command a ship across light-seconds and astronomical units. You see events when
their light reaches you. The clock keeps running while you think, so use **Space**
to pause and give orders, or **N** to skip ahead to the next report.

### First flight

Pick one of eight missions with **↑ / ↓**, change fleet and star system with
**← / →**, then press **Enter**. Each mission has a bonus commendation. Hover
the objective during flight to see the briefing and the conditions for that star.
The mission room records victories, best times and commendations.

Try **Lifeline** for a short first flight. A liner has broken up. Take an unarmed
rescue ship to two of the three lifeboats and return through the gate within
five hours. Each boat has its own air supply. Click a beacon or a flight card,
or use **1–3** to send the ship and **4** to extract. The helm brakes on approach.
Stay within 150,000 km at 80 km/s or slower for a full minute. Once two crews are
aboard, decide whether to head home or risk the remaining time on the third crew.
The replay shows when each transfer finished and how much air was left.

- Hold **G** over the map to preview a course. Blue shows the approach and
  amber marks braking. Right-click while holding **G** to fly to that point.
  The estimate assumes current drive power. Later turns, heat and avoidance
  can change the actual arrival time.
- Use **C** and **Shift+C** to cycle through live contacts in either direction.
  **F** frames the map and **T** tracks your ship.
- **Auto Pause** is optional. It stops on a newly located contact after losing
  all positions, a new missile threat, first hull damage, heat reaching 90%,
  or a crew boarding or running out of air. **Space** resumes.
- **Esc** opens the mission room and freezes the current game. Press **Esc**
  again to return. Deploying starts a fresh sortie. To try the same map again,
  open the gear menu and choose **Retry Same Map**. During jump selection, **Esc** first
  cancels the jump cursor.

### Sound

Switch fleets with **← / →** in the mission room to hear each score. Hover
over a fleet tab or the music slider to see the track name.

| Fleet | Score | Sound |
| --- | --- | --- |
| Luminal | Drift | Glass notes and bowed strings over a slow synth swell |
| Grim Dark | Iron Litany | Pipe organ, answering choirs, bells and heavy drums |
| Imperium | The Meridian Run | A horn call, plucked strings and a rolling 12/8 march |
| Culture | The Long Afternoon | Floating chords, breathy reeds and a five-beat harp pattern |

The music crossfades between fleets. Each score keeps its place when you
deploy, retry or resume. Movement and danger bring in extra layers. Heat
and dwindling air raise the pulse, while docking and pause ease it back.
Separate cues mark departure, crew transfers, victory and defeat. Sounds
follow the light-delayed picture and are throttled at high simulation speeds.

Press **M** to mute or open **Settings** beside the flight clock to set effects
and music separately. Defaults are 35% and 25%. The game runs silently if no
audio device is available. Linux source builds require ALSA development headers
(`alsa-lib` on Arch, `libasound2-dev` on Debian/Ubuntu).

### Jump drives

Destroyers, cruisers and battleships have a double-chevron **Jump** control at Helm. Select it,
then left-click any destination within 50 AU of the central star; the map switches to a crosshair.
Escape or right-click cancels destination selection. A jump spools for one simulation
hour, with a blinking triangle and countdown. During spooling, thrust, evasion,
screens, beam weapons and PD lasers are disabled. **Cancel** aborts the spool.
Screens rebuild from zero under their existing control mode, and accumulated heat remains.
Missiles and interceptor missiles remain usable during the spool. The jump drive
is a damageable installed component: damage or destruction prevents use, and a
jump-drive or power failure aborts an active spool. Repair permits a fresh spool.
Damaged propulsion or power also disables ordinary thrust. Damaged screens or
power cap screen charge at 50% (not 25% when both are damaged); recharge continues
at its normal rate. Repair restores the cap to 100%, followed by normal recharge.

Transit takes distance / (1 AU/s), cannot be cancelled, and preserves the ship's
normal-space velocity at departure. The ship is absent from normal space in transit;
its UI marker shows jump progress. Arrival resumes ballistic motion, with screens
recharging from zero. Jump is the game's only faster-than-light movement; sensor
information still travels at light speed, including old images of the departure.

Initial heat balance: spool input is **4× full-thrust drive heat**, scaled by class
thermal capacity, and arrival adds **100% of class heat capacity**. This intentionally
leaves a very hot ship whose normal thermal limits can inhibit thrust and lasers
after arrival. Heat dumping is unavailable during the jump sequence. These tuning
constants live in `crates/luminal-core/src/jump.rs`.

### Missile model

Offensive missiles inherit their launcher's velocity and physically accelerate,
coast and steer using received tracks. A hit roll occurs only after the missile
actually reaches its target's proximity envelope. Running away consumes its time
and fuel; launching aft into a closing pursuer benefits from relative motion.

| | LRM | SRM |
|---|---:|---:|
| Nominal range circle | 1.4 AU | 0.14 AU |
| Acceleration | 1,500 g | 3,000 g |
| Propulsion budget | 55,000 km/s | 40,000 km/s |
| Reactor lifetime | 120 min | 22 min |
| Terminal acquisition | 0.1 AU | 0.04 AU |
| Hit energy | 0.3 PJ | 0.175 PJ |
| Launcher cycle | 60 s | 30 s |

A stationary LRM shot at 1.4 AU boosts over approximately 0.4 AU, coasts over
0.9 AU and powers through the final 0.1 AU, taking about 107 minutes. Its baseline
hit roll is 37.5% before uncertainty, ECM and defence. SRMs have no cruise phase.
Range circles are nominal envelopes: inherited velocity, target motion, fuel and
reactor expiry determine actual reach. Fuel figures are acceleration integrals,
not instantaneous speeds; ordinary flight remains relativistic.

An amber **LAUNCH FLASH** and two rising notes tell you when you see a ship
fire a salvo. The flash identifies the contact for five seconds. Its target
and the number of rounds are still unknown. **N** stops on a new flash.

Each missile and interceptor needs its own sighting. New passive markers appear within
45 light-seconds at most, and a quiet round can slip closer. A ping at rating
100 can reveal a missile within 150 light-seconds when the echo returns.
Once acquired, its marker stays on the plot until the flight ends.

A red **INBOUND** warning counts missiles closing within 45 light-seconds of
your ship and shows the distance to the nearest one. The alarm sounds once
for the group. Distant reports from allies stay on the map.
Automatic interceptors have a **30 light-second** limit. The point-defence
lasers still reach **6 light-seconds**. Hover over PD in Fire Control for both.

Ships can still identify one another up close, inside 0.14 AU, even when cold.
A full-strength ping extends the reference ship resolution range from 1 AU
to 2 AU. A fresh resolved ship or station echo recovers 90% of the remaining
miss chance before the outer range penalty. The final multiplier is
`1 / (1 + (range / nominal_range)^4)`. At half range it retains 94% of the
roll. At the range circle it retains half, even with support. An ideal LRM
at its circle rolls 37.5% without support or 48.75% with a fresh echo.
Support lasts 60 seconds after receipt and fades over 15 seconds. Fire Control
marks supported estimates with PING. A ping loud enough to localize
hands the listener a firing solution on the transmitter and not its class.
Farther out the same pulse is only a bearing.

Auto-evade uses received missile motion and class performance to estimate whether
a dodge would demand a meaningful share of its correction reserve. It accounts
for upcoming missile acceleration, rejects low-payoff close dodges, and requires
more benefit when hot. Worthwhile burns commit to a lateral or oblique direction;
minor seeker corrections do not flip the ship back and forth. Standing helm
orders resume when no worthwhile threat remains. This is an estimate, not access
to the enemy's remaining fuel or a guarantee of escape.

Large hulls concentrate missiles into wider volleys; magazine and launcher counts
share one class loadout table in `ShipClass::missile_fit`.

| Class | SRM rounds / launchers | LRM rounds / launchers |
|---|---:|---:|
| Picket | 24 / 1 | — |
| Frigate | 14 / 1 | 12 / 1 |
| Destroyer | 24 / 4 | 21 / 3 |
| Cruiser | 30 / 6 | 42 / 6 |
| Battleship | 60 / 12 | 56 / 8 |

Full salvos are dangerous to ships with exhausted interceptor magazines; see
[salvo calibration](calibration/exhausted-defences.md) for controlled trials.
Own-ship map rings show LRM (1.4 AU), SRM (0.14 AU), and the nominal beam envelope
(6 light-seconds). Missile rings disappear when their magazines are empty.
Beyond the nominal 6 LS beam range, automatic fire requires at least 1 TJ
and 5% of emitted energy expected to couple, with transverse aim uncertainty
no wider than twice the beam radius. Coupling tapers smoothly from 6 to 10 LS, reaching zero at 10 LS.
Explicit directed fire beyond that wastes heat and power. Spinal mounts retain their separate 60 LS envelope. Emission footprints and point-defence rings are no longer drawn.
Weapon circles use thin yellow dots. When their on-screen radius exceeds 320 px
(and at least six label widths), small interior labels repeat every 30 degrees, curve along the circumference,
face inward, and use 50% alpha. Ship forecasts fade toward their endpoints;
red dashed target links show separation in LS or AU. Observed missile and
interceptor hits bloom red, while misses fade out over one real-time second.
Missed rounds keep coasting during the fade at their last received velocity and
the animation's starting time warp. Autozoom includes your target's selected
opponent as well as your own ship and target. The camera is allowed to know that
target relationship for convenience; plotted positions still use your tactical
picture, and the AI receives no extra targeting information.

**Free flight:** Left/Right turn; Up/Down adjust throttle (0–100%). Any arrow
cancels the current automatic manoeuvre or move-to order, retaining the weapon
target and camera tracking. Tap for 3°/5% adjustments; hold for smooth control.
At zero throttle the ship coasts; changing heading does not cancel velocity.
Navigation orders restore autopilot. Control rates use real time, not time warp.
The navigation readout shows free-flight mode and commanded throttle.

The combat log reports observed ship destruction (including the player's ship),
but suppresses missile/interceptor destruction messages. Enemy reports arrive
only after light travel and require a classified ship contact.

**Status:** an actively changing playtest, developed and tested on Linux.
Balance and interface details are experimental.

The game stamp is CalVer `YY.MM.SERIAL` (UTC). A clean checkout of tag `vYY.MM.N`
reports that version. `N` starts at 1 each month, so the first September 2026
release is `v26.09.1`. Every other tree, including local edits, reports
`YY.MM.0-dev`. The mission room shows the stamp. See `logs/latest.log` or `--version` for the commit. Cargo keeps the workspace
package version at `0.1.0` because a zero-padded month is not valid semver;
the stamp is applied when the binary is built.

```sh
cargo +1.98.0 run --locked -p luminal-cli -- --version
```

Tag a clean commit with the next free serial, then rebuild:

```sh
git tag -a v26.09.1 -m "Luminal 26.09.1"
```

## Install and run

**Omarchy:** see [the Omarchy installation guide](docs/OMARCHY.md) for a native
fullscreen game with an application launcher and icon. From an existing checkout,
run `./scripts/install-omarchy.py` after installing the listed dependencies.

### Star systems

Luminal uses Sol. Grim Dark uses Vesper, Imperium uses Kestrel, and Culture uses
Quiet Reach, each with distinct physical planets, moons and orbital layouts.
See [system details](docs/THEMES.md#physical-systems). The Sol map contains all eight planets, Earth's Moon, Phobos and Deimos, the four
Galilean moons, Titan/Rhea/Iapetus, Titania/Oberon, and Triton. Sizes and orbital
distances are rounded real-world values, with simple coplanar circular orbits
for flavour—not a precision ephemeris. A shared randomized starting epoch sets
their phases. All celestial positions remain frozen throughout the scenario;
ships still experience gravity and can orbit them normally. Deploy again from the mission room to reshuffle
the layout. Retry keeps the same seed. Set `LUMINAL_SEED=42` when launching to reproduce a particular game;
the seed is also written to `logs/latest.log`.

### Build

You need Git, a Rust toolchain, a native C/C++ build toolchain, and a desktop
session with working OpenGL drivers. The current build is tested with **Rust
1.98.0**. Install Rust with [rustup](https://rustup.rs/), then install that toolchain:

```sh
rustup toolchain install 1.98.0
```

On Debian/Ubuntu, these packages provide common native build and windowing
dependencies:

```sh
sudo apt install git build-essential pkg-config libx11-dev libxi-dev \
  libxcursor-dev libxrandr-dev libxinerama-dev libxkbcommon-dev \
  libwayland-dev libegl1-mesa-dev libgl1-mesa-dev
```

On Arch Linux:

```sh
sudo pacman -S --needed git base-devel pkgconf libx11 libxi libxcursor \
  libxrandr libxinerama libxkbcommon wayland mesa
```

Clone and start the desktop game:

```sh
git clone https://github.com/gersham/luminal-game.git
cd luminal-game
cargo +1.98.0 run --locked --release -p luminal-app
```

The first build downloads dependencies and may take several minutes. Subsequent
launches can use the built executable directly:

```sh
./target/release/luminal-app
```

Alternatively, install the executable into Cargo's binary directory:

```sh
cargo +1.98.0 install --locked --path crates/luminal-app
luminal-app
```

Ensure `~/.cargo/bin` is on your `PATH` if using the installed command. A graphical
Wayland or X11 session is required; the desktop app is not a headless server.
Windows and macOS installation have not been validated.

## Playing

In **Escort** you command a destroyer. A transport heads for its
departure region, an enemy warship threatens it, and an allied lunar station is
present. Other platforms are autonomous. Probes are currently disabled. The lunar
station has passive, active, and direction-finding sensors, with autonomous active
pings every 60 seconds and light-delayed reports to the escort.

The transport's exit point is randomized 6–10 AU from Sol. The raider starts
at rest in the Sol frame, uniformly placed in the union of the region within
5 AU of Sol and an ellipse from Sol to 1 AU beyond the exit, 4 AU wide at its
widest. An exclusion
circle forbids starts within 1 AU of Earth's initial position. These placement
boundaries are not shown on the map. The raider reassesses its route from
received tracks: it engages an escort that can meet it before the transport,
and pursues the transport when that route is clear. Known lunar-station sensor
coverage influences its approach; it reduces emissions and skirts or waits
outside that coverage when practical, but prioritizes fighting a nearby escort.
The exit location is known to the raider from the start; without a usable target
track, it heads to that exit to intercept the escaping transport.
The escort wins when the transport escapes or the raider is destroyed; the
raider wins if the transport is destroyed first.
The transport has 25 g nominal acceleration, one quarter of a warship's 100 g.

Escort starts on **AUTO speed**, tracking your selected ship with the transport
selected and an escort order. Without a localized enemy it joins 1 LS alongside;
with one, it screens up to 10 LS toward the nearest received enemy position. Use the clock above
the ship readout to pause or change speed. Fit and Track sit in the map's upper
right corner. The gear opens flight settings and Retry Same Map.
AUTO smoothly ranges from 5× at 1 LS through 10× at 10 LS,
50× at 0.1 AU and 300× at 1 AU to 1000× at 2 AU. It uses the nearest received
enemy track, allowing for uncertainty and two wall-seconds of projected closure.
Bearing-only search uses 100×; no contacts uses 1000×. Acceleration is gradual,
deceleration quicker, and pause freezes the speed. AUTO ramps from 5× at startup.
When a new group of missiles is inbound, AUTO immediately caps speed at
**10× for four real seconds** to give you time to react. Pausing preserves
the remaining time.
Selecting 1×, 10×, 50×, 100× or 1000× switches to manual speed; combat events
do not change manual speed. Retry restores AUTO.

| Control | Action |
| --- | --- |
| Space | Pause / resume |
| F / FIT | Fit the map |
| T | Track your command ship (default), smoothly auto-zooming to include the selected ranged target |
| L / S | Queue an LRM / SRM at the designated contact (same launch gates as buttons) |
| Shift+L / Shift+S | Queue all remaining LRMs / SRMs at that target; normal launch intervals still apply |
| P | Active sensor ping. Breaks silence and briefly lights up your ship |
| Q | Toggle silent running with the closed eye beside Ping |
| E / R | Cycle ECM / Screens: Auto → On → Off |
| A | Toggle automatic active pinging: Off / Auto |
| 1 / 2 / 3 | Close / Standoff / Flyby |
| 0 | Alongside |
| I / 4 | Intercept and match velocity |
| C / Shift+C | Cycle contacts forward / backward |
| Hold G | Preview a destination and right-click to fly there |
| N | Advance to the next event or stop advancing |
| Esc | Cancel jump selection, or open / leave the mission room |
| M | Mute / unmute |
| Drag with left or middle mouse button | Pan; cancels ship tracking |
| Mouse wheel | Zoom |
| Right-click a friendly | Escort: join 1 LS alongside, or screen up to 10 LS toward the nearest detected enemy |
| Shift+right-click map | Append a point to your ship's fly-through curve |
| Left-click an object | Set a persistent target; leaves movement unchanged |
| Right-click an enemy ship | Move toward that ship using the current helm mode |
| Right-click empty space / celestial | Fly to the point / orbit the body |
| Hover an object | Inspect details |

The chart is square at 16:10. On wider screens you see more space on either
side, with the same control panel width at a given window height. This works
in flight, rescue and replay. In combat, the clock, Helm and Fire Control
stay on the left as you switch stations. **Overview**
shows ship and contact readings. Select your ship readout for **Systems**
or select a contact readout for its latest damage report. **Fleet** includes
wing orders, probes, surrender and any mission-specific withdrawal.
Click the latest report or choose **Log** to read earlier reports.

Hover a helm icon for its name and shortcut. From left to right the commands
are Intercept, Flyby, Alongside, Standoff, Close, Coast and All Stop. Ping,
Decoy and Jump sit below. The firing arrow orders a volley. A clock in its
place means the next volley will wait for reload. **Cancel** releases the
queued rounds. Hover a weapon row for the detailed estimate.

Left-click a ship or use **C** to select a contact. The **ORDER →** line under
Helm shows the destination of your next manoeuvre. The line above it shows what
the pilot is flying now. Selection alone leaves that course intact. A helm
button or key sends the order to the ship on the **ORDER →** line.

Right-click a friendly to join its formation. Right-click a ranged contact
to fly toward it using the current mode. Both map orders leave your inspected
target alone and set the destination for subsequent helm commands.
**Coast** cancels the order and preserves velocity. **All Stop** brakes.

Your ship uses the same arrow and class chevrons as the fleet at every zoom
level. The plume shows burn strength, reaching 60 pixels at 120 g. Manual zoom
holds for ten seconds before automatic zoom eases back in.

Shift+right-click a series of map positions to draw a flight curve. You can pause
while plotting. The helm looks ahead through unevenly spaced points and lets
the ship drift a little around the line. It coasts past the last point. A new
manoeuvre or manual thrust replaces the route. Adding points preserves your
weapon target. Intercept and formation orders absorb small position changes.
Point destinations and rescue pickups still brake to a stop.

- **PING** sends a pulse. An opponent can see your flare before the echo
  returns. Ship echoes arrive after the round trip and range from an
  approximate position to an identity and condition report.
- **Silent running** (**Q**) starts a coast, holds fire, clears queued launches
  and suspends auto-ping, ECM and screens. The helm accepts new courses at
  up to 5 g. Stored heat builds up. At 85% you vent, flare and restore normal
  system modes. A manual ping, heat dump or jump also ends silence. Check the
  eye button for the remaining time. Old orders stay cancelled.
- **ACTIVE Auto/Off:** defaults Off. Auto repeats every 60 seconds until explicitly
  switched Off, even without contacts. Manual Ping is independent.
- **ECM On/Off/Auto:** defaults Auto; emits while a resolved enemy ship is known.
  Ratings default to ECM 100 and ECCM 50. Net advantage is target ECM minus observer
  ECCM, scaled by system health. Resolution reduction is `min(50%, net/(50+net))`
  for positive net advantage; otherwise zero. Bearing/Approximate reach is unaffected,
  and ECM still increases EF by 50%.
- **SCREENS On/Off/Auto:** defaults Auto and latches on after resolving an enemy ship.
  Screens recharge at 0.2% per minute; Off immediately removes absorption.
  Absorbed damage and a small idle load heat the shared reservoir.
- **LRM / SRM:** click to queue a launch. Long-range nuclear proximity missiles
  allow speculative bearing-only shots; short-range kinetic missiles need a
  resolved target. The banks reload independently in 60 and 30 game seconds.
  Each row estimates hit chance before enemy defences.
- **Main beam AUTO / DIRECT / HOLD:** automatic engagement, directed engagement
  of the selected contact, or cease fire. Point defence operates automatically.

### Manoeuvres

| Order | Behaviour |
| --- | --- |
| ALONGSIDE | Escort a friendly, screening detected enemies up to 10 LS; otherwise match alongside at 1 LS |
| INTERCEPT | Follow a fresh bearing. With a position fix, brake and match velocity at 1,000 km |
| FLYBY | Account for the other ship’s motion, make one fast pass, then coast |
| STANDOFF | Keep 15% beyond SRM range while LRMs remain; then 15% beyond beam range |
| CLOSE | Brake into beam range (2 LS) and match motion |

Standoff updates automatically when the last LRM is fired. Close and Standoff
use received range estimates, conservative braking and a continuous 3% station
band to avoid chasing small sensor corrections. Without a usable position they
coast. Automatic evasion remains a System Modes toggle and resumes the standing
order afterward. A fresh bearing is enough to start Intercept. The other four
orders need a position. An existing order coasts if the track goes stale and
resumes when a new report arrives. A completed Flyby stays complete.
Fitted banks keep their positions in Fire Control when empty. Their range rings disappear.

### Damage and information

Warships have 1,000 hull points, ablative armour, screens, and discrete systems.
Green systems are intact, orange damaged, and red destroyed. Grey means a known
power/dependency outage; blue-grey means unknown or stale, **not confirmed disabled**.
Target cards contain historical sensor reports, so they can lag visible actions.

A hit pushing stored screen absorption beyond rated capacity destroys the screen
generator, damages 1–3 other distinct installed systems, and removes 20% of maximum
hull, in addition to ordinary penetrating damage. A second hit on a damaged system
destroys it. Generator destruction vents the field and cannot trigger overload again.

### Emissivity and sensing

Hover over your ship readout to see its signature and what contributes to it.
**Dark** can slip out of sight, **Dim** is easy to lose, **Bright** accompanies
a sustained burn, **Flare** signals a sudden event and **Blazing** means open
radiators. The meter describes your own emissions. It cannot tell you which
opponents have seen you.

Coasting, silent running and stellar shade all reduce the steady signature.
Thrust, stored heat and ECM increase it. A manual or automatic ping leaves a
brief flare. Each missile that actually launches adds **0.32** to the base
emissivity factor (EF), including automatic interceptors. The total residue
halves every **90 game seconds**. A later shot adds its own share while older
shots keep fading. Queuing, cancelling and going silent leave existing residue
alone. Fire Control shows the next volley’s contribution on hover.

A new sighting starts a **20 game second** live track. Without another report,
the symbol dims and leaves a hollow last-known mark with growing uncertainty.
The mark cannot be selected or used for guidance. At **60 seconds** it
disappears. The log keeps the report, and a new sighting restores the contact
number. The same clock applies to both sides, starting when each report arrives.

For a reference ship at EF 1, passive Identity reaches 0.1 AU, Resolved 1 AU,
Approximate 5 AU and Bearing 20 AU. Ping reach has a separate 5 AU baseline
that scales up for bright ships. ECM and sensor damage can reduce
effective ranges. Approximate contacts have a biased ellipse
and estimated motion; resolved contacts gain class identity. Approximate passive
and active positions share a fixed random x/y offset per contact. Their ellipse
includes measurement and velocity uncertainty plus movement possible at 120g
since the light left the target (including relay delay). Repeated reports cannot
average away that offset. Resolved positions remove the ellipse and its offset.
Missiles launched at an ellipse aim at its center; their own resolved seeker
fix can correct the course only within acceleration and remaining correction
budget. A missile that cannot reach the target misses. Direction finding
requires operational DF and a source such as a drive, unmasked heat or a recent flare.
ECM alone does not qualify. Missiles are invisible to direction finding, including
their seeker pings. Map bearing spikes show only the command ship's measurements.
Damaged sensors halve their range. A ping condition report can be up to
60 seconds old from the original receipt. It alone cannot keep a track live.
Learned class identity persists when the contact returns.

Damaged propulsion disables thrust. Damaged power disables thrust, jump, active sensors
and weapons, while capping screens at 50%. Passive
sensors, direction finding and the ship mind have backup power; crew and damage
control remain operational. Destroyed power or an exhausted hull destroys a ship.
Subsystem critical probability scales smoothly with penetrating energy before
armour shares the damage: `1 - (1 - base_chance)^(damage / 1% maximum hull)`.
Base chance is 20%, rising to 40% below half hull and 80% below quarter hull.
At healthy hull, a 0.5% penetration has a 10.6% chance; 1% has 20%, and 2% has 36%.
Tiny grazes have correspondingly tiny chances; zero penetration has none. Missile screen punctures pass 25% of their energy
on a 35% roll; only a sufficiently damaging puncture guarantees a component shock.

Damage control repairs one damaged system per **twenty effective minutes**, with
power first, then damage control itself. A progress line and hover text show the
current repair. Crew, mind and damage-control damage slow repairs. Destroyed systems
cannot be repaired. Hull repair is separate: 1% per effective hour.

A destroyed ship mind disables damage control, propulsion, active sensors, ECM/ECCM,
screens and all weapons. Surviving crew retain backup passive and direction sensors.
A surviving mind can operate combat systems without crew, but cannot repair the ship.
With both crew and mind destroyed, every system is inactive and shown grey: a
lifeless hulk coasts without sensors, weapons, reactor charging or repairs.

The current matched-class balance results, commands, failure investigations, and
remaining limits are in [the September combat report](calibration/2026-09-28/report.md).

## Development and simulations

The repository is a Rust workspace:

- `luminal-core`: deterministic simulation, sensing, guidance, combat and damage.
- `luminal-app`: native egui/eframe client consuming faction-specific views.
- `luminal-cli`: headless scenarios and balance trials.

```sh
# Development client
cargo +1.98.0 run --locked -p luminal-app

# Tests and lint checks
cargo +1.98.0 test --locked --workspace
cargo +1.98.0 clippy --locked --workspace --all-targets -- -D warnings

# Five stationary frigate battles: interceptor stock 30,
# separation 0.002 AU, second ship's reaction delay 10 seconds
cargo +1.98.0 run --locked --release -p luminal-cli -- \
  --frigate-battle 5 30 0.002 10

# Compare silent running, thrust, pings, volleys and dumping across nine ranges
cargo +1.98.0 run --locked --release -p luminal-cli -- --sensor-sweep
```

CLI trials write CSV results to standard output. `calibration/` contains historical
balance experiments; their results may predate current tuning.

The desktop game writes combat and action diagnostics to `logs/latest.log` in its
working directory. Starting a new logged game replaces the previous log. Logs and
`target/` build outputs are excluded from Git.

See [Game mechanics](GAME_MECHANICS.md), [Architecture](ARCHITECTURE.md),
[Refinements](REFINEMENTS.md), and [TODO](TODO.md) for implementation notes and
design history. Some older sections describe earlier experiments or future plans;
the current-playtest section in the mechanics document takes precedence.

## Licence

No open-source licence has been granted. The workspace is currently marked
`UNLICENSED`; public visibility does not grant additional reuse or redistribution
rights.

Speeds above 0.01c display as fractions of light speed. All physical trajectories
are limited to 0.99c, including coasting and weapon courses; continued thrust at
the cap can turn the ship without accumulating excess momentum.
Flyby uses the received course to estimate a meeting point and makes a single
pass at full available thrust without approach braking. Evade prioritizes the earliest incoming missile's predicted
close approach and burns laterally at maximum available thrust, continually
reassessing threats until none remain, then coasting. It uses received tracks.
Beam effects connect displayed shooter and target positions. Point-defence lasers
engage inside 6 LS and fire repeatedly. Per-pulse odds are calibrated to about
50% cumulative interception over a full unsaturated approach, using observed
closing speed and the fitted battery cadence. Warship mounts recharge every
ten seconds. Larger batteries handle more simultaneous threats. Partial
coverage, saturation, heat and damage reduce interception. Both SRMs and LRMs
can be engaged before their respective burst ranges.
### Shared heat and radiators

Overview shows heat as a percentage and net heat flow under the dial.
Hover over the ship readout for stored heat and remaining rated burn time.
Internal energy accounting retains fractional joules.

Drive heat is quadratic in actual thrust: a 100% burn generates 100 times the heat
of a 10% burn. From cold, the rated maximum (120g for a frigate, 50g for a
transport) reaches the 100 PJ throttling threshold in about 3.1 hours, including passive
cooling. Baseline cooling offsets 50% rated thrust plus enabled screens for every class. A one-hour
full burn from cold stores 50 PJ. Above this threshold available thrust progressively falls, reaching zero
at 150 PJ. Coasting preserves velocity while cooling; the 0.99c ceiling remains.
Normal cooling combines that class-scaled baseline capacity with a two-hour reservoir time constant. At or below 50% thrust with screens on, a cold ship stays cold and a hot ship cools without dumping. The central gauge shows only net
heat flow: green cooling or red heating, beginning at the shared top of the gauge.
Fill uses a logarithmic 1 MW–1 PW scale, so small but real net rates remain visible.

Main beams and point-defense lasers share the heat budget and hold fire at its
150 PJ ceiling. Absorbed shield damage enters the ship heat reservoir immediately. Screens are
rechargeable hit-point capacity, not a separate thermal reservoir. Heat remains visible after engines stop; screens have no direct
signature multiplier. Enabled screens add 1% of rated full-drive heat, including
at full charge. They regenerate 0.2 percentage points of capacity per minute and
show 0% immediately when off or disabled. Routine navigation reserves heat headroom during
acceleration for braking and defence; Flyby and Evade use all thermally available
thrust. Manual commands also obey thermal limits.

**DUMP HEAT** toggles radiators for five times the normal cooling and 10 times normal thermal signature, cuts thrust and inhibits both main and point-defense lasers. The large exposed-radiator signature is a gameplay multiplier and falls as the ship
cools. Click **STOP DUMP** to close them and resume the retained movement and weapon orders.
The toggle remains on even after the ship has cooled.
Dumping is a visible tactical choice, not an automatic autopilot action. Sensor
reports of the increased signature still arrive at light speed.

The transport cruises toward departure at up to 25g. Once its delivered sensor
picture resolves an enemy ship, it stays in escape mode with a 50g ceiling toward
the destination. It still brakes for arrival and obeys thermal throttling; losing
the contact does not cancel escape mode. Its 50g thermal rating makes a 25g cruise
generate one-quarter of maximum drive heat.

**EVADE AUTO/OFF** (V) watches received tracks for closing, potentially damaging
missiles. AUTO is enabled by default. It temporarily substitutes a full lateral
burn, leaving the existing manual burn, destination, follow or route order intact;
when the threats clear it resumes that order. A new order issued during evasion
becomes the order to resume. Interceptor tracks do not trigger this response.
Heat dumping overrides evasion and keeps the drive off.

Missile evasion now works through physical displacement and fuel demand. The
terminal hit roll does not apply an extra flat evasion penalty after the missile
has already reached proximity. UI estimates still discount difficult crossing
motion, most strongly near nominal range. See the missile model above and the
[balance report](calibration/2026-09-28-rebalance/report.md) for measured outcomes.

Boost and terminal steering use the main engine; cruise correction is limited to
20% of rated acceleration and its allocated correction fuel. All offensive hits
require a swept close pass. SRMs require resolved targets at launch and acquire
terminal solutions inside 0.04 AU; their shotgun burst envelope remains 5,000 km.
LRMs can search approximate ellipses or bearings and acquire terminal solutions
inside 0.1 AU; their strike radius remains 29,979 km. Seeker reports travel at light
speed. Ship ping resolution reaches 2 AU at full strength before rating/ECM scaling.


### Ship selection and volleys

The deployment dialog chooses your ship and an equal raider before simulation starts.
Max G is the normal class-rated ceiling, limited by heat and damage. Rotation is
measured in simulation time for a 180-degree turn; attitude is independent of the
navigation thruster vector. Hull-mounted spinal fire must wait for alignment.

| Class | Hull | Armor | SRM / LRM magazine | SRM / LRM launchers | Interceptors | Max G | Turn |
|---|---:|---:|---:|---:|---:|---:|---:|
| Picket | 500 | 250 | 24 / 0 | 1 / 0 | 2 | 150 | 5s |
| Frigate | 1000 | 500 | 14 / 12 | 1 / 1 | 40 | 120 | 10s |
| Destroyer | 2000 | 1000 | 24 / 21 | 4 / 3 | 80 | 100 | 20s |
| Cruiser | 4000 | 2000 | 30 / 42 | 6 / 6 | 80 | 70 | 35s |
| Battleship | 8000 | 6000 | 60 / 56 | 12 / 8 | 120 | 50 | 60s |

Pickets have no offensive beam. Battleships add a 120-second spinal mount with
10 times its main beam energy (3 PJ), a 60 LS envelope (10 times the nominal beam band),
a broad Gaussian footprint, and a forward 2-degree firing gate. It shares beam
AUTO/DIRECT/HOLD controls and obeys power, heat dump and beam-system damage.
Main beam pulses are 75 TJ on frigates, 150 TJ on destroyers and cruisers, and
300 TJ on battleships. Battleships carry the capacitor capacity and recharge power
needed to fire their 3 PJ spinal pulse. Large ships scale their thermal and screen capacity; battleships have 12 times
frigate screen capacity and eight times the heat reservoir.

Each missile button queues a volley. Available launchers fire together, centered
on the firing bearing with 1 LS separation. The first volley is immediate.
Each bank then reloads for 30 seconds (SRM) or 60 seconds (LRM). The
opposing captain reassesses the target after each reload.
Damaged launcher banks halve volley size, rounded up; reload cadence is unchanged.
SRM and LRM banks have independent damage states. Queued volleys reserve rounds;
if damage reduces a queued volley, its unused reservation returns to the magazine.

While an escort is under Follow orders, the transport caps its departure burn at
75% of that escort's available thrust (50% while more than 2 LS from formation),
using received friendly telemetry. It retains the normal 25 G cruise / 50 G alerted
limits, and resumes independent escape when the escort leaves Follow. Follow
catch-up burns are exempt from the routine navigation heat-reserve throttle;
actual overheat and damage limits still apply.

Size signature scales with the cube root of class size: battleships are 2×
frigates at otherwise equal signature factors. Normal heat amplification is
`1 + heat_fraction` (1.65× at 65% heat), with a further 10× multiplier while dumping.
Sensor ratings are Picket 80, Frigate 100, Destroyer 125, Cruiser 160, Battleship 200.
Active/passive ranges scale by rating/100; ECM equals rating, ECCM half rating.

Point-defence laser batteries scale by class: Picket 1, Frigate 2, Destroyer 4,
Cruiser 6, Battleship 8. Each warship laser fires once per ten seconds with an independent recharge
clock. Each laser stays assigned to one locally detected missile through reload,
prioritizing the closest unassigned threat when it becomes free. Larger batteries
therefore defend against more simultaneous arrivals. Every shot adds
heat, and heat dumping, thermal limits, and subsystem damage still constrain fire.

### Fire-control solutions

Fire Control keeps separate rows for each fitted missile type and the beam.
Missiles show estimated hit chance before defence/ECM, arrival time, energy per
hit, available ammunition, effective volley size, queue and reload status.
Beams show predicted coupled energy, coupling fraction and transverse aim
uncertainty using the same prediction as automatic fire control. These are
estimates from received tracks; unknown values stay unknown. PD shows laser
heat/dump inhibition separately from interceptor stock. The first resolved enemy
ship is selected when there is no hostile target, without changing movement orders.

Each interceptor gets one burst against one missile and is spent on hit or miss.
A defending ship may launch a fresh interceptor at a surviving missile.
Interceptor guidance fits acceleration from received observations and leads the
powered trajectory, including motion during light delay. It must still reach the
100 km kill envelope with its limited correction fuel before rolling for a kill.
See [the interceptor calibration](calibration/2026-09-28-interceptors/report.md)
for accelerating-target tests and SRM salvo comparisons.
The [broader balance review](calibration/2026-09-29-review/report.md) covers
10,240 isolated missile shots, class matchups, defensive ammunition, evasion,
active sensors, alternate tactics and mission pacing, with reproducible runners
and raw results. The recommended Cruiser (80) and Battleship (120) interceptor
magazines are now fitted; see the [follow-up validation and pacing proposals](calibration/2026-09-29-capital-fits/report.md).

### Endgame and jumps

Ships now evaluate whether they can still fight or repair an escape route.
Losing AI prefers a jump withdrawal over destruction, or surrenders when it
cannot recover an escape. AI withdrawal concedes the objective only after
the vulnerable one-hour spool completes and removes the ship from the battle.
**Surrender** concedes immediately. Opponents receive these announcements and
outcomes after light delay.

Cycle **Automatic / Fight / Escape** repair goals in the System Modes panel. Power and
damage control remain first priorities, and changing goals preserves ongoing
repair work. **Next Tactical Event** advances the normal simulation until a
received tactical change, repair, jump or result, with a 24-hour limit.

Jump spooling has a sustained blue halo. Departure and arrival create large
blue blooms lasting four real seconds; withdrawing ships have a departure
bloom only. See the [endgame validation](calibration/2026-09-29-endgame/report.md)
for behavior, screenshots, regression coverage and the 20-mission survey.

### Fleet vocabulary

Choose Luminal, Grim Dark, Imperium or Culture in the mission room.
Each fleet has its own cover art, score and [system starfield](assets/sky/README.md). A fleet changes names,
the star system, travel geometry and gravity. All four use the same ship fits
and combat rules. Retry preserves the fleet and map.
See [theme vocabulary and future styling ideas](docs/THEMES.md).
For previews, `LUMINAL_THEME=Culture` selects a vocabulary and
`LUMINAL_SHIP_SELECT=1` includes startup in the screenshot workflow.

Class-specific pulse batteries, canister effects and the frigate's optional
support projector are described in [weapon fits and fleet roles](docs/WEAPON_FITS.md).

Enemy contact notifications use a low, descending two-strike chime with priority
over routine weapon sounds. Automatic tracking frames localized enemy ships as
well as the inspected unit, including while inspecting the escorted charge.
Bearing-only contacts cannot set a zoom distance. Manual pan/zoom overrides remain.

Player ships can surrender but cannot withdraw from the battle by jump. Normal
map jumps spool for one hour and require six hours of drive recovery after
arrival. Cancelling a spool leaves screens empty but does not start recovery.
The helm highlights jump selection, spooling and recovery. System Modes groups
ECM, screens, evasion, active sensors, radiators and cycling repair priorities.
When ship tracking is off, moving the pointer into the map's 24-pixel edge band
scrolls the map; speed increases toward the edge and follows the current zoom.

Observed ship destruction creates a ten-real-second flash, expanding shock ring,
secondary bursts and fading debris. Automatic warp changes are held for those
ten seconds; manual time controls remain available. The animation also runs
while paused and never reveals an unreceived destruction event.

Friendly SRMs visually leave their known launcher, cross the first light-second,
and blend into their current flight position over one real second. This is a
map animation only: simulation positions, hit checks and guidance are unchanged.
Unseen enemy launch positions are never invented.

Zoomed planets and moons use matching themed surface atlases, with illumination
from their system's star: pale gold for Sol, orange for Vesper, warm gold for
Kestrel and blue-white for Quiet Reach. Faint stellar shadow cones replace the
old sensor-shadow overlay; sensor line-of-sight occlusion still applies.
Cold ships (below 25% heat, no thrust) in full planetary or lunar umbra receive
half EF until they leave shade, heat up or thrust. Partial shade does not grant
this bonus. This halves emissivity, not detection range.

Art provenance and layout: [celestial atlases](assets/celestials/README.md).
Review-only [ship marker concepts](concepts/ship-icons/README.md) are not used by
the game. Close-up screenshot fixtures accept `LUMINAL_CELESTIAL=<body index>`
with `LUMINAL_SCREENSHOT=<file.ppm>`.
