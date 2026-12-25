# Hrst

An agent-native desktop application for early-stage house design, written in Rust.

**The AI states the intent, and a solver works out the geometry.** The model turns a
brief into a room program (rooms, sizes, connections, sides). It never picks a
coordinate. Hrst lays the rooms out, checks the result, and tells the model what
failed so it can try again.

The window has the conversation on the left and the house on the right, in 3D and as
a floor plan. Everything in it is Rust: the 3D view is drawn with `wgpu`, the rest
with `egui`. There is no browser and no JavaScript inside.

## Get it

Download `Hrst.exe` from the
[releases](https://github.com/barada02/Hrst/releases). It needs 64-bit Windows 10 or 11.
There is nothing to install: put the file in a folder of your choice and double-click it.
To have it in the Start menu or on the taskbar, right-click the file, or its icon on the
taskbar while it is open, and pin it.

Windows may warn that the publisher is unknown, because the file is not signed.

To build it yourself, or to work on the code, see [docs/DEVELOPING.md](docs/DEVELOPING.md).

## Use the window

```
cargo run --release -p hrst-app
```

- **Connect a model** under Settings: the address of any OpenAI-compatible server, the
  model's name and your key. The key goes into the password store of your system
  (Windows Credential Manager) and is only ever sent to the server it was saved for.
- **Describe a house** and watch: the rooms the model chooses, the solver finding
  places for them, what was assumed, and what cannot be done yet.
- **Ask for changes** in the same conversation. Click a room first, and "make this
  bigger" means that room. Rooms you did not mention may still move.
- **Compare layouts** at the bottom. "More layouts" does not use the AI.
- **Save** a project as one `.hrst` file, or export the 3D model (`.glb`), a 3D
  picture and the floor plan (`.svg`, `.png`). Unsaved work is still there the next
  time you open the app.

"See an example house" works without any AI.

## Use the command line

```
cargo build --release
target/release/hrst bench                  # test houses, no AI needed
target/release/hrst solve my-program.json  # lay out a room program, no AI needed
target/release/hrst design "A 2-bedroom house on a 10 x 12 m plot, kitchen facing east"
```

`design` and `bench --live` need an OpenAI-compatible server. Set these as environment
variables, or copy `.env.example` to `.env` and fill it in. The window uses them too,
until you save something under Settings:

| Variable | Example |
|---|---|
| `HRST_BASE_URL` | `https://api.openai.com/v1` or `http://localhost:11434/v1` |
| `HRST_MODEL` | the model's name |
| `HRST_API_KEY` | leave unset if the server needs none |

Each layout is written as a floor plan (`.svg`, `.png`), a 3D picture (`.png`), a 3D
model (`.glb`) and the building itself (`.json`). The window opens those `.json` files.

## Code

| Crate | Job |
|---|---|
| `hrst-doc` | Room program and building. A building is a wall graph in whole millimetres; rooms are found from the walls. |
| `hrst-solve` | Layout search (simulated annealing over slicing trees), doors and windows, and a separate checker. |
| `hrst-geom` | 3D meshes and glTF export. |
| `hrst-render` | Floor plans and 3D pictures, without a GPU. |
| `hrst-agent` | OpenAI-compatible client and the agent loop. |
| `hrst-app` | The window. |
| `hrst-cli` | The `hrst` command and the benchmark (`bench/briefs.json`). |

## Limits

- There is no undo yet. Earlier houses stay in the conversation, with a Show button.
- You cannot move a single wall yet. Changes go through the room program, and the
  house is laid out again.
- One storey, a rectangular outline, rectangular rooms, at most 16 rooms, no roof.
- The planning rules are common-sense defaults. Passing the checks does not mean a
  design meets a building code or is structurally safe.
