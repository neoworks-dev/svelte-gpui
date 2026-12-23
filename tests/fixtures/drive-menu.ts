// Runs the app in menu-app.ts the way the host does, reports the size of its scroller, and prints as JSON
// where it scrolled and how its rows look, for tests/menu-initial.test.ts. It runs in a process of its
// own: the bundle brings its own copy of the runtime, which must not meet the one other tests install
// their globals from.

import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { build } from "../../build.mjs";
import protocol from "../../protocol.json";

const globals = globalThis as any;
const operations: unknown[][] = [];
globals.host = {
  apply: (batch: string) => operations.push(...JSON.parse(batch)),
  io: () => {},
  fieldState: () => [],
  frameStats: () => [0, 0],
  clipboardText: () => "",
};

const outfile = join(mkdtempSync(join(tmpdir(), "svelte-gpui-menu-")), "app.js");
await build({ entry: new URL("./menu-app.ts", import.meta.url).pathname, outfile, sourcemap: false });
await import(outfile);
globals.__settle();

/** The operations of one kind. */
function named(name: string): unknown[][] {
  return operations.filter((operation) => operation[0] === protocol.operations.indexOf(name));
}

/** Tells the scroller how tall it is, as the host does after every layout that changes it. */
function layOut(height: number): void {
  globals.__event(scroller, "layout", JSON.stringify({ x: 0, y: 0, width: 200, height }));
  globals.__settle();
}

const scroller = named("createElement").find((operation) => operation[2] === "g-scroll")![1] as number;
layOut(280);
const scrolls = named("scrollTo");
// One `scrollTo` sends the left and then the top, so the last one says where it ended.
const openedAt = scrolls.at(-1)?.[3];
layOut(200);
const later = named("scrollTo").length - scrolls.length;

const looks = operations.map((operation) => operation[3]).filter((look) => typeof look === "string" && look.includes('"paddingX":77'));
const backgrounds = looks.map((look) => JSON.parse(look as string).background);

process.stdout.write(`\n@@${JSON.stringify({ openedAt, later, backgrounds })}\n`);
