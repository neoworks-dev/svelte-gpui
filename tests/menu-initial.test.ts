import { beforeAll, describe, expect, test } from "bun:test";

let run: { openedAt: number; later: number; backgrounds: string[] };

beforeAll(async () => {
  const driver = new URL("./fixtures/drive-menu.ts", import.meta.url).pathname;
  const child = Bun.spawn(["bun", driver], { stdout: "pipe", stderr: "pipe" });
  const [output, errors] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
  expect(await child.exited, errors).toBe(0);
  run = JSON.parse(output.slice(output.lastIndexOf("@@") + 2));
});

describe("a long menu that starts on its last row", () => {
  test("opens scrolled to that row", () => {
    // Twenty rows of 28 pixels, of which 280 pixels show.
    expect(run.openedAt).toBe(280);
  });

  test("does not scroll back to it when its size changes later", () => {
    expect(run.later).toBe(0);
  });

  test("draws only the highlighted row in the highlight's style", () => {
    expect(run.backgrounds).toHaveLength(20);
    expect(run.backgrounds.filter((background) => background === "#123456")).toHaveLength(1);
    expect(run.backgrounds[19]).toBe("#123456");
  });
});
