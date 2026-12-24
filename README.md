# Hrst

An agent-native desktop application for early-stage house design, written in Rust.

**The AI states the intent, and a solver works out the geometry.** The model turns a
brief into a room program (rooms, sizes, connections, sides). It never picks a
coordinate. Hrst lays the rooms out, checks the result, and tells the model what
failed so it can try again.

Status: step 0, a command-line program. There is no window yet.

## Use

```
cargo build --release
target/release/hrst bench                  # test houses, no AI needed  
target/release/hrst solve my-program.json  # lay out a room program, no AI needed
target/release/hrst design "A 2-bedroom house on a 10 x 12 m plot, kitchen facing east"
```

`design` and `bench --live` need an OpenAI-compatible server. Set these as environment
variables, or copy `.env.example` to `.env` and fill it in:

| Variable | Example |
|---|---|
| `HRST_BASE_URL` | `https://api.openai.com/v1` or `http://localhost:11434/v1` |
| `HRST_MODEL` | the model's name |
| `HRST_API_KEY` | leave unset if the server needs none |

Each layout is written as a floor plan (`.svg`, `.png`), a 3D picture (`.png`), a 3D
model (`.glb`) and the building itself (`.json`).

## Code

| Crate | Job |
|---|---|
| `hrst-doc` | Room program and building. A building is a wall graph in whole millimetres; rooms are found from the walls. |
| `hrst-solve` | Layout search (simulated annealing over slicing trees), doors and windows, and a separate checker. |
| `hrst-geom` | 3D meshes and glTF export. |
| `hrst-render` | Floor plans and 3D pictures, without a GPU. |
| `hrst-agent` | OpenAI-compatible client and the agent loop. |
| `hrst-cli` | The `hrst` command and the benchmark (`bench/briefs.json`). |

## Limits

- One storey, a rectangular outline, rectangular rooms, at most 16 rooms, no roof.
- The planning rules are common-sense defaults. Passing the checks does not mean a
  design meets a building code or is structurally safe.
