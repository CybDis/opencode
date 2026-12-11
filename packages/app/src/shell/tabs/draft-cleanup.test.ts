import { describe, expect, test } from "bun:test"
import { hasComposerContent } from "@/composer/prompt-parts"
import type { Prompt } from "@/composer/schema"
import { settleLeftDrafts, type LeftDraftContent } from "./draft-cleanup"

const text = (content: string): Prompt => [{ type: "text", content, start: 0, end: content.length }]

const cases: Array<[string, Prompt, unknown[], boolean]> = [
  ["an empty prompt", text(""), [], false],
  ["blank text", text("  \n\t "), [], false],
  ["text", text(" fix the build "), [], true],
  [
    "an attachment",
    [
      {
        type: "attachment",
        attachmentID: "a",
        filename: "a.png",
        mime: "image/png",
        content: "@a.png",
        start: 0,
        end: 6,
      },
    ],
    [],
    true,
  ],
  ["a context item without text", text(""), [{ type: "file", path: "src/a.ts" }], true],
]

describe("hasComposerContent", () => {
  test.each(cases)("%s", (_, prompt, items, expected) => {
    expect(hasComposerContent({ prompt, context: { items } })).toBe(expected)
  })
})

describe("settleLeftDrafts", () => {
  test("discards only drafts known to be empty and keeps waiting on unknown ones", () => {
    const content = new Map<string, LeftDraftContent>([
      ["empty", "empty"],
      ["typed", "content"],
      ["loading", "unknown"],
      ["promoted", "gone"],
      ["shown", "empty"],
    ])

    expect(settleLeftDrafts([...content.keys()], "shown", (draftID) => content.get(draftID) ?? "unknown")).toEqual({
      discard: ["empty"],
      forget: ["empty", "typed", "promoted", "shown"],
    })
  })
})
