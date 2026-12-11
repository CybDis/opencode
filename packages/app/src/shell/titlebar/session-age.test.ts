import { describe, expect, test } from "bun:test"
import { elapsedLabel, sessionActivitySince } from "./session-age"

const language = {
  t: (key: string) => key,
  plural: (key: string, count: number) => `${key}:${count}`,
}

const label = (seconds: number, working = false) =>
  elapsedLabel(language, { since: 1_000_000, now: 1_000_000 + seconds * 1000, working })

describe("elapsedLabel", () => {
  test.each([
    [0, false, "sidebar.inbox.time.now"],
    [59, false, "sidebar.inbox.time.now"],
    [42, true, "sidebar.inbox.elapsed.seconds:42"],
    [52 * 60, false, "sidebar.inbox.elapsed.minutes:52"],
    [2 * 3600 + 5, true, "sidebar.inbox.elapsed.hours:2"],
    [86_400, false, "sidebar.inbox.elapsed.days:1"],
    // A clock behind the session's own timestamp reads as now rather than a negative age.
    [-30, false, "sidebar.inbox.time.now"],
  ])("%is (working %p)", (seconds, working, expected) => {
    expect(label(seconds, working)).toBe(expected)
  })
})

describe("sessionActivitySince", () => {
  const time = { created: 1, updated: 50, busy: 40, idle: 30 }

  test("ages a working session from its current run and an idle one from when it went idle", () => {
    expect(sessionActivitySince({ time }, true)).toBe(40)
    expect(sessionActivitySince({ time: { ...time, idle: 45 } }, false)).toBe(45)
    expect(sessionActivitySince({ time: { created: 1, updated: 50 } }, true)).toBe(50)
  })
})
