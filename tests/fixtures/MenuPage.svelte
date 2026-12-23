<!-- A long menu that starts on its last row and marks the highlight itself. For tests/menu-initial.test.ts. -->
<script lang="ts">
  import { Menu } from "@neoworks/svelte-gpui/ui";

  const items = Array.from({ length: 20 }, (_, index) => ({ label: `Row ${index}` }));
</script>

<Menu {items} initial={19} maxHeight={280} itemStyle={{ paddingX: 77 }} highlightStyle={{ background: "#123456" }} />
