export * as SessionHookMessage from "./hook-message.js"

import type { Message } from "@opencode/ai/effect"
import type { SessionRequestMessage } from "@opencode/plugin/effect/session"

/** A request message as core builds it. `metadata` is the stored Session message's, for hooks to read. */
export type RequestMessage = Message & { readonly metadata?: Record<string, unknown> }

type Metadata = { readonly native?: unknown; providerMetadata?: unknown }

/** Hooks see provider metadata as `providerMetadata`, its name before `@opencode/ai` called it `native`. */
export const toHook = (message: RequestMessage | SessionRequestMessage) =>
  move(message, toProviderMetadata) as SessionRequestMessage

/** Back to `native`: the hook's `native` if it set that key, otherwise `providerMetadata`. */
export const fromHook = (message: SessionRequestMessage) => move(message, toNative) as RequestMessage

// `@opencode/ai` constructors drop keys they don't know, so hook objects also answer to `native`, hidden from
// spreads and `Object.keys`, for a plugin that rebuilds a message from the parts it was given.
const nativeAlias = {
  configurable: true,
  get(this: Metadata) {
    return this.providerMetadata
  },
  set(this: Metadata, value: unknown) {
    this.providerMetadata = value
  },
}

const toProviderMetadata = (value: object) => {
  const native = Object.getOwnPropertyDescriptor(value, "native")
  if (native?.get || (!native && !Object.hasOwn(value, "providerMetadata"))) return value
  const { native: _, ...rest } = value as Metadata
  return Object.defineProperty(
    { ...rest, providerMetadata: native ? native.value : rest.providerMetadata },
    "native",
    nativeAlias,
  )
}

const toNative = (value: object) => {
  if (!Object.hasOwn(value, "providerMetadata")) return value
  const { native, providerMetadata, ...rest } = value as Metadata
  return { ...rest, native: Object.hasOwn(value, "native") ? native : providerMetadata }
}

const move = (message: { readonly content: ReadonlyArray<object> }, rename: (value: object) => object) => {
  const content = message.content.map(rename)
  if (rename(message) === message && content.every((part, index) => part === message.content[index])) return message
  return rename({ ...message, content })
}
