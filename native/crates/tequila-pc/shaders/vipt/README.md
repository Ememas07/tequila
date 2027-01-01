# The programs of VIPT

Version 0.4.2 of <https://github.com/noasden/VIPT> by noasden.

Licence: GPL-3.0-or-later (the text is the repository's `LICENSE`). VIPT's own repository says GPL-3.0-only; its authors allow version 3 or any later one for
what this repository has of it, here and in `src/render/vipt`.

`build_vipt.rs` compiles them for three sizes of picture; `src/render/vipt` runs them.

They are VIPT's files as they are, but for:

- `trace.hlsl`: an instance without triangles is one whose place is `0xfffffffe` or `0xffffffff`. This renderer writes both, VIPT's host only the second.
- `guides.hlsl`: it reads the memory of the paths at `t7` in space 0, as this renderer's passes put buffers behind their textures (VIPT: `u8`), and its includes are beside it.

VIPT's programs `noPanes`, `paths` and `notes`, and its forms of others for other hosts, are still in these sources but are not compiled here: none of
its four profiles needs them in this renderer. Nor are `gleamForm` and `waterFacing`, which it needs beside raw mirrors: this renderer has what they give (`src/render/vipt/record.rs`).
