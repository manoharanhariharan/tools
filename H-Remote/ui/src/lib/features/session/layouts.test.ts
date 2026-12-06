import { describe, expect, it } from "vitest";
import {
  availableLayouts,
  autoLayout,
  defaultTracks,
  isLayoutValid,
  resizeTracks,
  resolveLayout,
  seamFraction,
} from "./layouts";

function cells(layout: ReturnType<typeof autoLayout>): number {
  return layout.cells.length;
}

describe("session grid layouts", () => {
  it("auto layout balances every count from 1 to 12", () => {
    for (let count = 1; count <= 12; count += 1) {
      const layout = autoLayout(count);
      expect(cells(layout)).toBe(count);
      expect(layout.rows * layout.columns).toBeGreaterThanOrEqual(count);
      expect(isLayoutValid(layout)).toBe(true);
    }
    expect(autoLayout(2).columns).toBe(2);
    expect(autoLayout(4)).toMatchObject({ columns: 2, rows: 2 });
    expect(autoLayout(9)).toMatchObject({ columns: 3, rows: 3 });
  });

  it("linear layouts produce N columns or rows", () => {
    const cols = resolveLayout("cols", 6);
    expect(cols).toMatchObject({ columns: 6, rows: 1 });
    expect(isLayoutValid(cols)).toBe(true);
    const rows = resolveLayout("rows", 5);
    expect(rows).toMatchObject({ columns: 1, rows: 5 });
    expect(isLayoutValid(rows)).toBe(true);
  });

  it("every offered preset fits the session count without overlaps", () => {
    for (let count = 2; count <= 9; count += 1) {
      for (const option of availableLayouts(count)) {
        const layout = resolveLayout(option.id, count);
        expect(layout.cells).toHaveLength(count);
        expect(isLayoutValid(layout), `${count}:${option.id}`).toBe(true);
        for (const cell of layout.cells) {
          expect(cell.column + cell.spanX).toBeLessThanOrEqual(layout.columns);
          expect(cell.row + cell.spanY).toBeLessThanOrEqual(layout.rows);
        }
      }
    }
  });

  it("falls back to automatic when a preset does not match the count", () => {
    const layout = resolveLayout("4-left", 6);
    expect(layout.id).toBe("auto");
    expect(layout.cells).toHaveLength(6);
    expect(isLayoutValid(resolveLayout("does-not-exist", 3))).toBe(true);
  });

  it("never hides a session for any tab count", () => {
    for (let count = 2; count <= 12; count += 1) {
      const options = availableLayouts(count);
      expect(options.some((option) => option.id === "auto")).toBe(true);
      for (const option of options) {
        expect(resolveLayout(option.id, count).cells.length).toBe(count);
      }
    }
  });

  it("supports the wide and spanning presets", () => {
    const wide = resolveLayout("2-wide-left", 2);
    expect(wide.cells[0]).toMatchObject({ column: 0, spanX: 2 });
    const left = resolveLayout("4-left", 4);
    expect(left.cells[0]).toMatchObject({ column: 0, row: 0, spanY: 3 });
    const top = resolveLayout("3-top", 3);
    expect(top.cells[0]).toMatchObject({ spanX: 2 });
    expect(isLayoutValid(top)).toBe(true);
  });
});

describe("session grid seams", () => {
  it("starts with equal tracks for every layout", () => {
    const tracks = defaultTracks(resolveLayout("4-grid", 4));
    expect(tracks.columns).toEqual([1, 1]);
    expect(tracks.rows).toEqual([1, 1]);
    expect(defaultTracks(autoLayout(6)).columns).toHaveLength(3);
  });

  it("moves the seam by the dragged delta in pixels", () => {
    const next = resizeTracks([1, 1], 0, 100, 1000, 120);
    expect(next[0]).toBeCloseTo(600);
    expect(next[1]).toBeCloseTo(400);
    expect(next[0] + next[1]).toBeCloseTo(1000);
  });

  it("clamps both sides to the minimum pane size", () => {
    const next = resizeTracks([1, 1], 0, 5000, 1000, 120);
    expect(next[0]).toBeCloseTo(880);
    expect(next[1]).toBeCloseTo(120);
    const back = resizeTracks([1, 1], 0, -5000, 1000, 120);
    expect(back[0]).toBeCloseTo(120);
    expect(back[1]).toBeCloseTo(880);
  });

  it("keeps tracks outside the dragged pair untouched", () => {
    const next = resizeTracks([1, 1, 1], 1, 100, 1200, 100);
    expect(next[0]).toBeCloseTo(400);
    expect(next[1]).toBeCloseTo(500);
    expect(next[2]).toBeCloseTo(300);
  });

  it("ignores invalid seams and unmeasured grids", () => {
    expect(resizeTracks([1, 1], 1, 100, 1000)).toEqual([1, 1]);
    expect(resizeTracks([1, 1], -1, 100, 1000)).toEqual([1, 1]);
    expect(resizeTracks([1, 1], 0, 100, 0)).toEqual([1, 1]);
    expect(resizeTracks([1, 1], 0, Number.NaN, 1000)).toEqual([1, 1]);
  });

  it("never produces NaN when the pair is narrower than two minimums", () => {
    const next = resizeTracks([1, 1], 0, 100, 100, 120);
    expect(next.every((value) => Number.isFinite(value))).toBe(true);
    expect(next[0]).toBeCloseTo(50);
    expect(next[1]).toBeCloseTo(50);
  });

  it("reports the seam position as a fraction of the content box", () => {
    expect(seamFraction([1, 1], 0)).toBeCloseTo(0.5);
    expect(seamFraction([3, 1], 0)).toBeCloseTo(0.75);
    expect(seamFraction([1, 1], 1)).toBe(0);
    expect(seamFraction([], 0)).toBe(0);
  });
});
