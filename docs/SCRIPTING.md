# Script nodes

A script node runs a few lines of Python between wires: logic, arithmetic on results, picking
among blobs, building text. It has no access to files, the network or the system, it cannot touch
pixels, and every run has a time limit (50 ms by default). The interpreter is Monty, a Python
subset written in Rust (see [spikes/monty.md](spikes/monty.md)).

## Using one

In the node editor, right-click the canvas and choose "Add a script". Select the node and, in the
properties pane:

1. Add pins: each input pin becomes a variable of the script with the pin's name, and each output
   pin is something the script must give back. A pin name uses letters, digits and `_` and does not
   start with a digit. A pin cannot have an image, region or transform type.
2. Wire the input pins like the inputs of any tool node (or bind them to a tag).
3. Write the script. It ends with a dictionary that has a value for each output pin:

       big = [b for b in blobs if b['area'] > 200]
       {'count': len(big), 'biggest': max(big, key=lambda b: b['area'])['center'] if big else {'x': 0, 'y': 0}}

The pane says whether the script compiles. A run that fails (a division by zero, a missing key, a
script that runs too long) fails the node with the reason, like any other node, and the scan goes on.
A script with the same inputs as the last run is not run again.

## What a script sees

| Pin type | In the script |
| --- | --- |
| BOOL | `bool` |
| SINT to ULINT | `int` (a value out of range for the pin's type is an error when the script gives it) |
| REAL, LREAL | `float` (a script may give an `int` for a float pin) |
| STRING | `str` |
| point | `{'x': .., 'y': ..}`; a script may also give `[x, y]` |
| line | `{'a': point, 'b': point}` |
| circle | `{'center': point, 'radius': ..}` |
| ellipse (read only) | `{'center', 'radius_x', 'radius_y', 'angle_deg'}` |
| blob (read only) | `{'area', 'center', 'perimeter', 'bounding_box': {'center', 'width', 'height', 'angle_deg'}}` |
| edge (read only) | `{'position', 'strength', 'rising'}` |
| list of T | `list` |
| record | `dict` |

## Where it lives in the code

- `visioncore`: `NodeKind::Script(ScriptNode)`, the `ScriptEngine` trait, validation of pins and
  inputs. The executor runs a script node through an engine it is given
  (`Executor::with_script_engine`); without one the node fails.
- `crates/scripting`: `MontyEngine`, the value conversion (`convert.rs`) and the limits. The runtime
  and the studio's local runtime always have it.
- Studio: the properties pane (script text, pins, compile check), "Add a script" in the canvas menu,
  and result cells in the spreadsheet for the output pins.

## State between scans

Tick "Keeps state between scans" in the properties pane to let a script remember things. The
script then has one more variable, `state`, a dictionary that is empty on the first scan, and its
result dictionary must have a `'state'` entry, which becomes `state` in the next scan:

    n = state.get('n', 0) + 1
    {'count': n, 'state': {'n': n}}

- State is plain data: `None`, bool, int, float, str, lists (a tuple becomes a list) and
  dictionaries with text keys, at most 32 levels deep and 64 KiB as JSON. A script that gives
  anything else (a set, a class) fails with a message, and the old state stays.
- A script that keeps state runs in every scan, also when its inputs did not change.
- No pin may be called `state` while the box is ticked.
- State lives in the executor, so it is lost when the runtime stops or restarts, and starts
  again from empty when the script text changes. It is not saved with the job. A program that is
  loaded again with the same script text keeps it.
- A scan that fails in this node keeps the state of the last scan that worked.

## Not done

- Reading and writing tags from inside a script. Decided without the user (2026-12-18, default, open
  to dispute in #118): not planned. A script reads and writes tags through its pins and the tag
  bindings of the node, so the data flow stays visible in the graph and a script cannot reach a tag
  nobody wired.
- Running scripts in worker processes (`monty-pool`), so a crash of the interpreter takes only a
  worker down. The time and recursion limits are set; a stack overflow or allocator failure inside the
  interpreter would still end the runtime process, and systemd would start it again.
- A memory limit.

## Time limit

Every run is stopped after 50 ms unless the node has its own time limit: tick "Own time limit" in
the properties pane and set 1 to 1000 ms. The limit is saved with the node (`time_limit_ms`).
