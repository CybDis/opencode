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
export const toHook = (message: RequestMessage | SessionRequestMessage) =>
  move(message, toBoth) as SessionRequestMessage

/** Back to `native` alone. */
export const fromHook = (message: SessionRequestMessage) => move(message, toNative) as RequestMessage

// Metadata values hooks were given, to tell which of the two keys a hook changed.
const given = new WeakSet<object>()
const isObject = (value: unknown) => typeof value === "object" && value !== null
const isGiven = (value: unknown) => isObject(value) && given.has(value)

// A `providerMetadata` the hook changed wins; otherwise `native` does.
const resolve = (value: Metadata) => {
  if (!Object.hasOwn(value, "native")) return value.providerMetadata
  if (!Object.hasOwn(value, "providerMetadata") || isGiven(value.providerMetadata)) return value.native
  return value.native === undefined || isGiven(value.native) ? value.providerMetadata : value.native
}

const toBoth = (value: Metadata) => {
  if (!Object.hasOwn(value, "native") && !Object.hasOwn(value, "providerMetadata")) return value
  const metadata = resolve(value)
  if (isObject(metadata)) given.add(metadata)
  const same = (key: keyof Metadata) => Object.hasOwn(value, key) && value[key] === metadata
  if (same("native") && same("providerMetadata")) return value
  return { ...value, providerMetadata: metadata, native: metadata }
}

const toNative = (value: Metadata) => {
  if (!Object.hasOwn(value, "providerMetadata")) return value
  const { providerMetadata: _, ...rest } = value
  return { ...rest, native: resolve(value) }
}

const move = (message: { readonly content: ReadonlyArray<object> }, rename: (value: object) => object) => {
  const content = message.content.map(rename)
  const renamed = rename(message)
  if (renamed === message && content.every((part, index) => part === message.content[index])) return message
  return { ...renamed, content }
}
