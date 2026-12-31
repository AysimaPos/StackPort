# StackPort — performance notes

## What "light" means here
StackPort's own cost is the Tauri process plus its WebKit helpers. The services it supervises
(nginx, php-fpm, mysqld) cost what they cost; the app's job is not to add to them.

An idle StackPort should be doing **nothing**: no file it reads on a timer, no status it polls, no
work at all while the window is hidden. Everything the UI learns, it learns from an event the
backend emits when something actually happened.

## Timers that exist (audited 2026-09-18)
`rg 'setInterval|setTimeout|requestAnimationFrame' src --glob '!*.test.*'` returns exactly three
hits; the Rust side adds one, in the adoption path only.

| Where | Interval | Stopped by |
|---|---|---|
| `src/features/logs/LogsPage.tsx` — the log follow poll | 1 s, doubling to a 5 s ceiling after five reads that brought no bytes; back to 1 s the moment bytes arrive | `clearInterval` in the effect's cleanup: on unmount, when "Takip et" is unchecked, when another source is picked, and whenever `document.visibilityState` is `hidden` |
| `src/stores/toasts.ts` — toast dismissal | one-shot, 6 s | fires once and is gone; a toast dismissed by hand leaves a timer that only filters an id nothing holds |
| `src/stores/jobs.ts` — `waitForJob`'s give-up timeout | one-shot, 30 min | `clearTimeout` when the job finishes, when the timeout itself fires, and `cancelJobWaits()` — which `src/app/App.tsx` runs in its root cleanup, so no wait survives the tree that armed it |
| `src-tauri/src/process/child.rs` — liveness of an **adopted** daemon | 500 ms `kill(pid, 0)` | ends when that process exits. Only daemons adopted from a previous run are polled (`Managed::adopted`); one StackPort spawned itself is awaited with `child.wait()`, which costs nothing while it runs |

Nothing else repeats. `process/health.rs`'s 200 ms poll runs only inside `wait_healthy` while a
service is starting; `supervisor/monitor.rs` awaits the child's exit instead of polling for it; the
DNS server awaits its UDP socket and TCP listener (its two 10 ms sleeps are receive-error backoff,
not a loop); and jobs, services, packages and settings all reach the UI through events.

## How to measure
1. Build the release bundle (`pnpm tauri build`) and open `StackPort.app`.
2. Start every service from the Servisler page and wait until each one is "Çalışıyor".
3. Leave the window open on the Panel and do not touch it.
4. `sh scripts/measure-idle.sh 120`

The script only reads: `pgrep -f` to find the processes and `ps -o %cpu=,rss=` to sample them, every
two seconds, into a temporary directory it deletes on exit. It needs no `sudo` and writes nothing
outside `/tmp`. `%CPU` is a fraction of one core, as `ps` reports it; `PEAK RSS` is the largest
resident size seen during the sample.

Measure the bundle, never `pnpm tauri dev`: the dev build carries an unminified bundle and a live
Vite websocket, and its numbers say nothing about what the user will run.

## The bar
Idle `%CPU` for the StackPort process and its webview helpers together should sit under **1.0 %**
over a two-minute sample with the Panel open, and their RSS under **250 MB** (a WKWebView-based app
on Apple Silicon is 120–200 MB before anything else). The services' own RSS is recorded next to it
for context, not judged against this bar.

A sample that misses the bar is written down here as it was measured, with what was running at the
time — the number is reported honestly, not tuned until it looks good.

## Results
| Date | macOS | Build | App %CPU | App RSS | Services RSS | Notes |
|---|---|---|---|---|---|---|
| 2026-12-31 | 27.3.1, Apple M1 | release bundle 0.1.0 | 0.05 % | 190 MB (app 102, web content 87) | MySQL about 240 MB | 60 s with the Panel open; WebKit helpers shared between apps are not counted |
