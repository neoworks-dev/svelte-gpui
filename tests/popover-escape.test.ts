import { beforeAll, describe, expect, test } from "bun:test";

interface Seen {
  outer: boolean;
  inner: boolean;
  appHeard: number;
}

let run: { inner: Seen; outer: Seen; after: Seen };

beforeAll(async () => {
  const driver = new URL("./fixtures/drive-popover.ts", import.meta.url).pathname;
  const child = Bun.spawn(["bun", driver], { stdout: "pipe", stderr: "pipe" });
  const [output, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
  expect(await child.exited, errors).toBe(0);
  run = JSON.parse(output.slice(output.lastIndexOf("@@") + 2));
});

describe("Escape with focus in a popover", () => {
  test("closes the innermost popover, and nothing under it hears the key", () => {
    expect(run.inner).toEqual({ outer: true, inner: false, appHeard: 0 });
  });

  test("closes the popover around it on the next press", () => {
    expect(run.outer).toEqual({ outer: false, inner: false, appHeard: 0 });
  });

  test("reaches the app once no popover is open", () => {
    expect(run.after.appHeard).toBe(1);
  });
});
