# Rune, the harbor scribe

The [NES companion Nib](https://github.com/pueo-labs/Tokens4NES/blob/main/docs/wait-companion.md) gave us a useful rule. A player should be able to tell something about the work by watching the character. Rune is an older figure in the same role. A riveted cap with a long nose guard, a copper beard and a sea-green cloak give him a Norse silhouette. He carries a book and a quill.

## Rune's Desk

![Dialogue mode with OWL, the opening and a generated exchange](previews/terminal-reply.png)

Start with **42-runes-desk.sfc** in the [playtest kit](playtest.md#super-story-terminal). R selects OWL. Y copies it into the input line. A adds letters from the keyboard, B erases, and Select inserts a space. Press L and R together to cycle the opening. Press Start to submit.

| Mode | What goes to the model for OWL |
| --- | --- |
| Free | `OWL` |
| Dialogue | `The owl said, "` |
| Night | `One night, a little owl` |

You can replace OWL with up to eight letters and spaces. The two guided modes lowercase the topic. The first line on the page shows the supplied opening in green. The model writes the darker lines below it. Free mode sends your text unchanged. The openings are sentence starters for a story model. They do not confer instruction following, factual answers or conversation memory.

Each completed prompt position adds a mark and changes Rune's pose. He can hold still between marks. B stops and keeps the original topic, opening choice and decoding setting. Use X to change the sampling setting and run again. The same setting starts with the same seed. After the reply, Y opens a separate cache inspector. B returns to the page.

The guided editor appears on builds with 32 or more positions. The shorter editions use the compact editor below, with the same reading page for generated text.

![Rune reading while the eleven-position terminal processes FOG](previews/rune-terminal.png)

## Postcard Harbor

![Rune with the caption A LITTLE SAILBOAT AT DUSK](previews/rune-postcard.png)

Press Start on a print. Select clears the caption and Rune lowers his board. A adds a letter, B takes one back. His pose follows the length of the draft, so erasing a letter also reverses his last gesture. Start prints without a character over the artwork. These gestures show your edits. They make no claim about how long the print took.

## Cartridge notes

Both screens use [one sprite routine](../src/rune.inc) and [one set of drawings](../tools/tokens4snes-cli/src/rune.rs). Eight small objects cover 16 by 32 pixels at x 208, y 40 in the editors or x 232, y 16 beside the reply. During forced blank the routine loads 768 bytes of 4bpp tiles at VRAM word $4000, 16 colors at CGRAM entry 128 and 544 bytes of hidden OAM. A foreground VBlank update sends 32 bytes on DMA channel zero. No extra model state, SRAM or interrupt handler is needed.

The [gallery replay](verification.md) checks both views. The next work in [#97](https://github.com/pueo-labs/tokens4snes/issues/97) is a layer readout, a game integration and measurements of NMI peak, parity and cost with the companion enabled and disabled.
