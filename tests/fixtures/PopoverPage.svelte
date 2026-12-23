<!--
  A popover in a popover, in an app whose own window listener also takes Escape, as a dialog's
  keymap does. For tests/popover-escape.test.ts.
-->
<script lang="ts">
  import { Popover, View } from "@neoworks/svelte-gpui/ui";

  let outer = $state(true);
  let inner = $state(false);
  let appHeard = $state(0);

  // What the test reads, since nothing can look at a screen here.
  (globalThis as any).__page = {
    // Opened after the outer one, as a press inside it would.
    openInner: () => (inner = true),
    open: () => ({ outer, inner }),
    appHeard: () => appHeard,
  };

  /** The app's own Escape, listening since before any popover opened. */
  function appKey(event: KeyboardEvent): void {
    if (event.key === "Escape") {
      event.preventDefault();
      appHeard += 1;
    }
  }
</script>

<svelte:window onkeydown={appKey} />

<Popover bind:open={outer} at={[0, 0]} focusPanel={false}>
  <View style={{ width: 111 }} focusable></View>
  <Popover bind:open={inner} at={[0, 0]} focusPanel={false}>
    <View style={{ width: 222 }} focusable></View>
  </Popover>
</Popover>
