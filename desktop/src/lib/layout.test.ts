// The server panel's least height over the log on Home (pages/Home.tsx passes it to the divider).
import { expect, it } from "vitest";
import { serverPanelMin, USABLE_LOG } from "./layout";

const CAP = 599;

it("keeps all of the cap while the panel's content is not measured", () => {
  expect(serverPanelMin(null, 600, CAP)).toBe(CAP);
  expect(serverPanelMin(null, null, CAP)).toBe(CAP);
});

it("holds Runtime whole as well as the open tab while that leaves a usable log", () => {
  const need = { open: 350, runtime: 480 };
  expect(serverPanelMin(need, 480 + USABLE_LOG, CAP)).toBe(480);
  expect(serverPanelMin(need, null, CAP)).toBe(480);
});

it("leaves the log its usable height over a Runtime that is not shown, and less only under the open tab", () => {
  const need = { open: 350, runtime: 480 };
  expect(serverPanelMin(need, 480 + USABLE_LOG - 1, CAP)).toBe(479);
  expect(serverPanelMin(need, 350 + USABLE_LOG, CAP)).toBe(350);
  expect(serverPanelMin(need, 350 + USABLE_LOG - 1, CAP)).toBe(350);
  expect(serverPanelMin({ open: 480, runtime: 480 }, 480 + USABLE_LOG - 1, CAP)).toBe(480);
});

it("never lowers the log, nor moves it by a jump, as the window grows", () => {
  for (const need of [{ open: 250, runtime: 506 }, { open: 350, runtime: 540 }, { open: 520, runtime: 480 }, { open: 300, runtime: 700 }]) {
    let last = 500 - serverPanelMin(need, 500, CAP);
    for (let space = 501; space <= 1000; space++) {
      const log = space - serverPanelMin(need, space, CAP);
      expect([0, 1]).toContain(log - last);
      last = log;
    }
  }
});

it("holds an open tab taller than Runtime, and never more than the cap", () => {
  expect(serverPanelMin({ open: 520, runtime: 480 }, 1000, CAP)).toBe(520);
  expect(serverPanelMin({ open: 700, runtime: 480 }, 631, CAP)).toBe(CAP);
  expect(serverPanelMin({ open: 300, runtime: 700 }, 1000, CAP)).toBe(CAP);
});
