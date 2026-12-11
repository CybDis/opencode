/** What a draft the user left holds: `unknown` while its composer loads, and for good after its load failed. */
export type LeftDraftContent = "gone" | "unknown" | "empty" | "content"

/**
 * Settles the drafts the user navigated away from. An empty one closes; one with content, one that is gone (promoted
 * or closed) and the one the route shows again stop being tracked. A draft whose content is unknown keeps waiting,
 * so a draft that is still loading, or that failed to load, is never taken for empty.
 */
export function settleLeftDrafts(
  left: readonly string[],
  current: string | undefined,
  content: (draftID: string) => LeftDraftContent,
) {
  const outcomes = left.map((draftID) => ({ draftID, content: draftID === current ? "current" : content(draftID) }))

  return {
    discard: outcomes.flatMap((item) => (item.content === "empty" ? [item.draftID] : [])),
    forget: outcomes.flatMap((item) => (item.content === "unknown" ? [] : [item.draftID])),
  }
}
