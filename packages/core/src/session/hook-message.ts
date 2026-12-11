export * as SessionHookMessage from "./hook-message.js"

import type { Message } from "@opencode/ai/effect"
import type { SessionRequestMessage } from "@opencode/plugin/effect/session"

/** A request message as core builds it. `metadata` is the stored Session message's, for hooks to read. */
export type RequestMessage = Message & { readonly metadata?: Record<string, unknown> }

type Metadata = { readonly native?: unknown; readonly providerMetadata?: unknown }

/**
 * Hooks see provider metadata as `providerMetadata`, its name before `@opencode/ai` called it `native`, and as `native`
 * with the same value, so a part spread into an `@opencode/ai` constructor, which drops `providerMetadata`, keeps it.
 */
export const toHook = (message: RequestMessage) => move(message, toBoth) as SessionRequestMessage

/** Back to `native` alone: a `providerMetadata` the hook changed or removed wins, otherwise `native` does. */
export const fromHook = (message: SessionRequestMessage) => {
  // Only `@opencode/ai` constructors make class instances, and they drop `providerMetadata` themselves.
  const rebuilt = Object.getPrototypeOf(message) !== Object.prototype
  return move(message, (value) => toNative(value, rebuilt)) as RequestMessage
}

// Metadata values hooks were given, to tell which of the two keys a hook changed.
const given = new WeakSet<object>()
const isObject = (value: unknown) => typeof value === "object" && value !== null
const isGiven = (value: unknown) => isObject(value) && given.has(value)

const toBoth = (value: Metadata) => {
  if (!Object.hasOwn(value, "native")) return value
  if (isObject(value.native)) given.add(value.native)
  return { ...value, providerMetadata: value.native }
}

const toNative = (value: Metadata, rebuilt: boolean) => {
  const { providerMetadata, ...rest } = value
  // A hook that drops `providerMetadata` from an object it was given removes the metadata.
  if (!Object.hasOwn(value, "providerMetadata"))
    return rebuilt || !isGiven(value.native) ? value : { ...rest, native: undefined }
  const changed = !isGiven(providerMetadata) && (providerMetadata !== undefined || isGiven(value.native))
  return !Object.hasOwn(value, "native") || changed ? { ...rest, native: providerMetadata } : rest
}

const move = (message: { readonly content: ReadonlyArray<object> }, rename: (value: object) => object) => {
  const content = message.content.map(rename)
  const renamed = rename(message)
  if (renamed === message && content.every((part, index) => part === message.content[index])) return message
  return { ...renamed, content }
}
