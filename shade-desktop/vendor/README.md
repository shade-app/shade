Copies of two crates from Freya 0.5.4 (MIT, https://github.com/marc2332/freya), with these changes:

- `freya-winit/src/drivers/surface.rs`: text gamma on macOS is 1.0 instead of 0.0, so light text on dark is not thickened.
- `freya-components/src/cursor_blink.rs`: the text cursor blinks without fading, so an idle window is not redrawn all the time.
- `freya-components/src/input.rs`: text that the app puts in a box leaves the cursor at its end, and a quick click from one box into another keeps the focus.

To move to a newer Freya, copy the new crates here and make the same changes (search for "Shade:").
