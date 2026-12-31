# ADR 0007 — A large world: heights, sectors and levels chosen by error

**Status:** accepted (2026-12-29) with the plan of M16. The owner approved decision 3, which changes ADR 0003.

## Context

M16 asks for a world of 8 × 8 km: 16,384 cells of 64 m. Today a cell is one baked mesh and one triangle mesh
for collision. The streamer loads 5 × 5 cells around the camera, and nothing stands behind them.

- The collision of a cell takes about 260 KB in memory. 16,384 of them are 4 GiB, as much as a WASM
  module can address. The client loads all collision as well, because its prediction runs the server's movement code.
- The meshes of all cells would be 1.8 GB on the GPU, and the camera draws every mesh whole.
- Every entity costs the main thread time in every frame: 100,000 take 21 ms.
- ADR 0003 settled that terrain is authored on a heightfield and baked to cell meshes.

## Decision

1. **Terrain is stored as heights,** one file for each sector of 4 × 4 cells: 129 × 129 values in `f32`, 2 m
   apart. Sectors repeat the heights of a shared edge, and the cook refuses two that differ. The file has room for more layers. The
   painted weights of M18.10 get a file of their own, since only the picture needs them.
2. **Collision reads the heights, not triangles made from them.** A cell of 33 × 33 heights is 4.3 KB. The triangles
   of a square follow from its four heights and one fixed diagonal, from (x + 1, y) to (x, y + 1) as `greybox_gen` has it today, are made when a cast needs them, and go through the same
   `f64` casts as all others. A triangle's id comes from its cell, square and half, so server and client break ties alike.
3. **The picture shows the same triangles that collide.** A cell's mesh is built from the heights, on a worker thread, when the cell loads,
   and the coarse mesh of a sector when the game starts. Neither is baked or in the package. This replaces the second half of ADR 0003's decision 6 ("and baked to cell meshes"), approved by the owner on 2026-12-29,
   and saves about 1.6 GB of package and 16,384 cooked files. Only coarser levels differ from the heights, by a known error.
4. **Far away, a sector is one mesh.** 1,024 of them, with heights 8 m apart, are always loaded: 140 MB of data on the GPU with
   levels and skirts. Nearer, a sector draws its 16 cells instead: where its error would be more than half a pixel, or a texel of a cascade that reaches it, and within 512 m at the least.
   It switches in one frame, when all of them are loaded, so there is no hole and never both. Skirts close the edges, as deep
   as the errors on both sides together.
5. **A client loads the heights of its whole world when it starts,** about 68 MiB for 8 × 8 km. In M16 a networked client loads all collision when it connects, as
   before. Once a world has too many props for that, their triangles stream, and the prediction does not
   step until those around the player are there.
6. **A level of detail is an error in metres,** and a view says how much error it allows at a distance: one pixel for the camera (half a pixel for the ground, since M16.10), one texel
   for a cascade, which for what it covers is never finer than the camera's: it would shadow the coarser surface that the camera draws. The error is the measured distance between two surfaces. The GPU takes the coarsest level that fits, for each instance and view.
   Levels are lists of indices over the mesh's own vertices. Skinned meshes keep M15's third of a texel.
7. **What stands in a cell and never moves is not an entity.** A placed prop is a mesh, a material, a place, a turn and a size. The small
   ones are listed in one file for each sector and go to the GPU once, when it loads; the large ones of a world are in one file, read at the
   start and always loaded. The triangles that it collides with are part of its cell's. It has a small collision mesh of its own, or none.

## Alternatives

- **A height for each centimetre in 16 bits** would halve decisions 2 and 5. Rounding would move today's ground
  by up to 5 mm and the recorded movement traces with it. The file's version leaves the way open.
- **parry's `HeightField`** has Y up and no stable ids, and would need a wrapper around every call.
- **Clipmaps or tessellation on the GPU** need fewer triangles, but the picture would not be made of the triangles that collide, and caves or
  mesh patches would be a second system beside them.
- **A quadtree of levels** over the whole world keeps the triangle count constant at any size. Two steps, cell and sector, are enough for 8 km.
- **meshoptimizer** makes better coarse meshes at the same number of triangles. It is a C++ library. It is the first thing to try if the triangle budget does not hold.
- **Blending between levels.** At one pixel of error a switch should not be seen, which pictures with and without levels test (M16.11), and temporal anti-aliasing smooths the rest.
- **Baked cell meshes** need no work at load, but they are the largest part of the package, can come late from the disk, and a brush would
  have to cook them.
- **Entities with cheaper bookkeeping.** It would help every scene, but a million of them would still be walked.

## Consequences

- `.ccol` goes to version 2 with a section for heights. A reader of version 1 would skip that section and have no ground, so it must refuse
  the file. Client and server change together.
- A script finds no tree and cannot remove one. A harvestable tree is an entity that takes the place of a prop, which is a later decision.
- The limits hold on ground where a sector is at most about 0.27 m off its heights (0.5 m before M16.10, which allows the ground half a pixel). Rougher ground shows its cells farther out and costs more calls and triangles.
- A world larger than about 16 × 16 km needs a third step beyond the sector, and collision that streams on the client.
- Sculpting (M18.9) changes the heights of a sector, and of up to four at a corner. Meshes follow at once, and only collision is cooked again. Painting (M18.10) changes the file of weights and cooks no collision.
- A sector's files carry its ground and its small props, a world's file the large ones, and a cell's collision the triangles of its props.
  What M19 needs beyond that, such as doors and chests in 16,384 cells, is decided there.
