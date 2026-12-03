import { describe, expect, it } from "vitest";
import { pickNext } from "./spatial";

const box = (x: number, y: number, w = 100, h = 150) => ({ x, y, w, h });

describe("pickNext", () => {
  const from = box(100, 100);
  const cands = [box(220, 100), box(340, 100), box(100, 280), box(220, 280), box(-20, 100)];
  it("moves right to the adjacent card", () => expect(pickNext(from, cands, "right")).toBe(0));
  it("moves down to the card below, not diagonally", () => expect(pickNext(from, cands, "down")).toBe(2));
  it("moves left", () => expect(pickNext(from, cands, "left")).toBe(4));
  it("returns -1 when nothing is there", () => expect(pickNext(from, cands, "up")).toBe(-1));
});
