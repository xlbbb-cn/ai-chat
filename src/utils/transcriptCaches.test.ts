import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createReasoningCache } from "./transcriptCaches";

describe("createReasoningCache", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("coalesces one wave of row asks into a single batch call", async () => {
    const calls: number[][] = [];
    const cache = createReasoningCache(async (ids) => {
      calls.push(ids);
      return ids.map((id) => [id, `trace-${id}`]);
    });

    const a = cache.fetch(10);
    const b = cache.fetch(11);
    const a2 = cache.fetch(10); // in-flight dedup
    expect(calls).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(25);
    expect(await Promise.all([a, b, a2])).toEqual(["trace-10", "trace-11", "trace-10"]);
    expect(calls).toEqual([[10, 11]]);
    expect(cache.get(11)).toBe("trace-11");
    // Cached hit does not touch the backend again.
    await expect(cache.fetch(10)).resolves.toBe("trace-10");
    expect(calls).toHaveLength(1);
  });

  it("caches an empty answer for rows without reasoning so they are not re-asked", async () => {
    const fetchRows = vi.fn(async (_ids: number[]) => [] as Array<[number, string]>);
    const cache = createReasoningCache(fetchRows);
    const result = cache.fetch(42);
    await vi.advanceTimersByTimeAsync(25);
    await expect(result).resolves.toBe("");
    expect(cache.get(42)).toBe("");
    await vi.advanceTimersByTimeAsync(50);
    expect(fetchRows).toHaveBeenCalledTimes(1);
  });

  it("deduplicates concurrent prefetches and fetches before the window fires", async () => {
    const fetchRows = vi.fn(async (ids: number[]) =>
      ids.map((id) => [id, `t${id}`] as [number, string]),
    );
    const cache = createReasoningCache(fetchRows);
    cache.prefetch([1, 2, 3]);
    const p = cache.fetch(2);
    await vi.advanceTimersByTimeAsync(25);
    await expect(p).resolves.toBe("t2");
    expect(fetchRows).toHaveBeenCalledTimes(1);
    expect(fetchRows.mock.calls[0][0]).toEqual([1, 2, 3]);
  });

  it("chunks very large batches so SQL parameter lists stay bounded", async () => {
    const sizes: number[] = [];
    const cache = createReasoningCache(async (ids) => {
      sizes.push(ids.length);
      return ids.map((id) => [id, "x"]);
    });
    cache.prefetch(Array.from({ length: 300 }, (_, i) => i + 1));
    await vi.advanceTimersByTimeAsync(25);
    expect(sizes).toEqual([128, 128, 44]);
  });

  it("evicts least-recently-used entries when character budget is exceeded", async () => {
    const cache = createReasoningCache(
      async (ids) => ids.map((id) => [id, "1234567890"] as [number, string]),
      25,
      100,
    );
    const p1 = cache.fetch(1);
    await vi.advanceTimersByTimeAsync(25);
    await p1;
    const p2 = cache.fetch(2);
    await vi.advanceTimersByTimeAsync(25);
    await p2;
    const p3 = cache.fetch(3);
    await vi.advanceTimersByTimeAsync(25);
    await p3;
    expect(cache.get(1)).toBeUndefined();
    expect(cache.get(2)).toBe("1234567890");
    expect(cache.get(3)).toBe("1234567890");
  });

  it("lets callers retry after a failed batch instead of caching an error", async () => {
    let fail = true;
    const fetchRows = vi.fn(async (ids: number[]) => {
      if (fail) throw new Error("locked");
      return ids.map((id) => [id, "ok"] as [number, string]);
    });
    const cache = createReasoningCache(fetchRows);
    const failed = cache.fetch(5);
    const settled = failed.catch((e: unknown) => e);
    await vi.advanceTimersByTimeAsync(25);
    expect(await settled).toBeInstanceOf(Error);
    expect(cache.get(5)).toBeUndefined();

    fail = false;
    const retry = cache.fetch(5);
    await vi.advanceTimersByTimeAsync(25);
    await expect(retry).resolves.toBe("ok");
  });
});
