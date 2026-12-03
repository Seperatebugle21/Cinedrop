import { describe, expect, it } from "vitest";
import { bytes, clock, duration, episodeCode, yearOf } from "./format";

describe("format", () => {
  it("formats clocks", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(65)).toBe("1:05");
    expect(clock(3725)).toBe("1:02:05");
    expect(clock(NaN)).toBe("0:00");
  });
  it("formats sizes and durations", () => {
    expect(bytes(1536)).toBe("1.5 KB");
    expect(bytes(5 * 1024 ** 3)).toBe("5.0 GB");
    expect(duration(5400)).toBe("1h 30m");
    expect(episodeCode(1, 2)).toBe("S01E02");
    expect(yearOf("2008-2013")).toBe(2008);
  });
});
