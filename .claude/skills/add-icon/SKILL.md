---
name: add-icon
description: Add or redraw an editor icon in the engine's own style — brief for Astra, check at 16 px next to its neighbours, wiring into the panel. Use whenever an editor surface needs an icon that `engine/icons` does not have, or an icon is hard to recognise.
---

The set is drawn by Astra (`gpt-6.3-astra`) in one style, which
`docs/editor-ui-style.md` describes. Every new icon is drawn by Astra too, so
the set stays one set. This is the owner's choice for icons and comes before
the model table in `CLAUDE.md`; pass the model to Codex by name, because
`.codex/config.toml` sets another one.

## Steps

1. **Look first.** `ls engine/icons`: the set has many icons that no panel uses
   yet. Take one of those if it says the right thing.
2. **Name what it must say** in one sentence, and list the icons it is shown
   with or could be taken for. Name the file after the meaning (`collider`),
   not the shape (`green-box`).
3. **Have Astra draw it** (Codex, `gpt-6.3-astra`, high effort). Give it:
   - `docs/editor-ui-style.md`, and the sentence and the list from step 2;
   - three to five existing SVGs that are closest in meaning;
   - the sheet command below, and the task to look at the result at 16 px and
     redraw it at least three times;
   - for an icon the user has not described: three different ideas, not three
     versions of one.
4. **Compare it at real size**, next to the icons from step 2:

   ```bash
   cargo run -p icon_sheet -- .scratch/icon.png engine/icons/new.svg engine/icons/neighbour.svg
   ```

   Look at the 16 px column first. Reject it if you need the file name to know
   what it is, or if two rows look alike.
5. **Show the user the sheet** and get a yes before it is merged.
6. **Draw it in the panel** as `docs/editor-ui-style.md` ▸ Drawing an icon in a
   panel says.
7. **Test:** `cargo test -p rust_engine --lib --features editor editor::icons`
   checks canvas and colours. Editor goldens that show the icon change:
   review them.

Done when the user has seen the icon at 16 px, the tests pass, and a screenshot
of the panel shows it.
