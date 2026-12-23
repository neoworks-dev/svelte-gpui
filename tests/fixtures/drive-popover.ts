// Runs the app in popover-app.ts the way the host does, presses Escape where focus would be, and prints
// what was open after each press as JSON, for tests/popover-escape.test.ts. It runs in a process of its
// own: the bundle brings its own copy of the runtime, which must not meet the one other tests install
// their globals from.

import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "../../build.mjs";

const globals = globalThis as any;
const operations: unknown[][] = [];
globals.host = {
  apply: (batch: string) => operations.push(...JSON.parse(batch)),
  io: () => {},
  fieldState: () => [],
  frameStats: () => [0, 0],
  clipboardText: () => "",
};

const outfile = join(mkdtempSync(join(tmpdir(), "svelte-gpui-popover-")), "app.js");
await build({ entry: new URL("./popover-app.ts", import.meta.url).pathname, outfile, sourcemap: false });
await import(outfile);
globals.__settle();
const page = globals.__page;
page.openInner();
globals.__settle();

/** The element the app gave this width, which is how the test tells the popovers' contents apart. */
function elementOfWidth(width: number): number {
  return operations.find((op) => op[3] === `{"width":${width}}`)![1] as number;
}

/** Presses Escape on the focused element and reports what is open then. */
function escapeOn(element: number): unknown {
  globals.__event(element, "key", JSON.stringify({ key: "Escape" }));
  globals.__settle();
  return { ...page.open(), appHeard: page.appHeard() };
}

const outer = elementOfWidth(111);
const inner = elementOfWidth(222);
// The last one goes to the window, as a key does when nothing has focus.
const log = { inner: escapeOn(inner), outer: escapeOn(outer), after: escapeOn(0) };

process.stdout.write(`\n@@${JSON.stringify(log)}\n`);
