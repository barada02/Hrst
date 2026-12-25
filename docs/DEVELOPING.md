# Picking up the work

Where Hrst stands, how to get it running again, and what comes next. The
[README](../README.md) explains what the app does and how to use it.

State on 26 December 2026, version 0.1.0:

- The window and the command line both work. All tests pass.
- The benchmark passes 25 of 25 without AI, and 25 of 25 through a real model
  (`deepseek-v4p1-flash-1214` on Fireworks).
- **Next: changes that keep the rest of the house in place, and undo.** See
  [What comes next](#what-comes-next).

## Set up a computer

1. Install [Rust](https://rustup.rs) (1.95 or newer) and, on Windows, the "Desktop
   development with C++" part of the Visual Studio Build Tools.
2. Clone the repository.
3. Copy `.env.example` to `.env` and fill in the server, the model and the key. Git
   ignores `.env`, so it is never in a clone. The window can also be set up under Settings.
4. Run `cargo run --release -p hrst-app`.

The first release build takes 15 to 20 minutes on a laptop with 8 GB of memory, because
of the graphics libraries. After that it takes under a minute. Add `-j 2` to keep the
computer usable meanwhile.

## Check a change

```
cargo test --release --workspace
cargo run --release -p hrst-cli -- bench          # the solver, no AI
cargo run --release -p hrst-cli -- bench --live   # the AI too; about 70,000 tokens
```

Run the live benchmark after any change to the instructions in `hrst-agent/src/lib.rs`.
Also try a few briefs that are not in the benchmark. The model sometimes dropped a
request without saying so, and only new, messy briefs showed it.

The window can be tried without hands:

| Option | What it does |
|---|---|
| `--example` | makes the example house |
| `--say "TEXT"` | sends a message to the AI |
| `--view 3d`, `plan` or `settings` | chooses the view |
| `--select ROOM` | selects a room |
| `--shot FILE.png` | saves a picture once everything has settled, then closes |
| `--after SECONDS` | takes that picture at a set time instead |

| Variable | What it does |
|---|---|
| `HRST_DATA` | another folder for the app's own files. Set it when testing, or you change your real project. |
| `WGPU_BACKEND`, `WGPU_ADAPTER_NAME` | another graphics system (`dx12`, `vulkan`, `gl`) or graphics card |

The app's own files are in `%APPDATA%\Hrst`: `last.hrst` (safety copy of the open
project), `settings.json` (never the key) and `crash.txt` (written after a crash).

## How it works

```
brief -> AI -> room program -> solver -> building -> checker -> window, files
          ^                                            |
          +---------- what failed, in words -----------+
```

1. **The AI writes a room program** (`hrst-doc/src/program.rs`): rooms, sizes, sides
   and links. It never gives a coordinate, because models are poor at placing things.
2. **The solver places the rooms** (`hrst-solve/src/search.rs`). It cuts the footprint
   in two, again and again, until every piece is a room, so rooms always fill the house
   exactly. Simulated annealing looks for the best cuts. `openings.rs` adds doors and windows.
3. **The checker judges the finished building** from its walls alone (`check.rs`). It
   shares no code with the search, so it can catch the search being wrong.
4. **If something failed**, the AI is told what, and tries again, up to four times.

Decisions worth keeping:

- A building is a graph of walls in whole millimetres. Rooms are found from the walls
  and never stored as shapes of their own.
- A saved file cannot claim that its checks passed. They are run again when it is opened.
- The key is only sent to the server it was saved for.
- On Windows the app uses DirectX 12 and does not touch Vulkan. An Intel driver (UHD 620)
  crashes the whole program as soon as Vulkan is asked about a window.
- The AI and the solver run on their own threads (`hrst-app/src/worker.rs`), so the
  window never freezes.

## What comes next

1. **Changes that keep the rest of the house in place.** Today each change searches again
   from nothing, so rooms nobody mentioned can move. An idea to start from: begin the
   search at the layout on the screen, and make moving an unmentioned room cost something.
2. **Undo and redo.** For now, earlier houses stay in the conversation with a Show button.
3. **Show what a change does** in 3D, to accept or refuse it.
4. **An installer** that adds Hrst to the Start menu. Today it is a single `.exe`.
5. Later: two storeys, L-shapes, roofs, and IFC export for other building software.

Not tried by hand yet: turning and zooming with the mouse, the Save, Open and Export
dialogs, and saving a key under Settings. The code behind them is tested in part, but
start by trying these.

## Make a release

Change the version in `Cargo.toml`, commit and push, then build in PowerShell. The extra
flags keep your folder names, and so your user name, out of the files: `RUSTFLAGS` for the
Rust code, `CFLAGS` for the encryption library, which is written in C. Everything is
compiled again, which takes about 20 minutes.

```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$HOME\.cargo=cargo --remap-path-prefix=$PWD=hrst"
$env:CFLAGS = "-d1trimfile:$HOME\"
$env:CARGO_TARGET_DIR = "$PWD\target\publish"
cargo build --release --locked -p hrst-app -p hrst-cli
Copy-Item target\publish\release\hrst-app.exe target\publish\Hrst.exe
Copy-Item target\publish\release\hrst.exe target\publish\hrst-cli.exe
```

Search both files for your user name before publishing them. Then:

```powershell
gh release create v0.2.0 target\publish\Hrst.exe target\publish\hrst-cli.exe --title "Hrst 0.2.0" --notes "What is new"
```
