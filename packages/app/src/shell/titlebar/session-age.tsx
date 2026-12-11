import { createContext, createEffect, onCleanup, Show, useContext, type Accessor, type JSX } from "solid-js"
import { createStore } from "solid-js/store"
import type { SessionInfo } from "@opencode/client/promise"
import { useLanguage } from "@/runtime/i18n/language"
import { workingSince } from "./inbox-working"

type Language = Pick<ReturnType<typeof useLanguage>, "t" | "plural">

/** The age of a row's newest activity, as the inbox shows it: seconds while it works, then now, minutes, hours, days. */
export function elapsedLabel(language: Language, input: { since: number; now: number; working: boolean }) {
  const seconds = Math.max(0, Math.floor((input.now - input.since) / 1000))

  if (input.working && seconds < 60) return language.plural("sidebar.inbox.elapsed.seconds", seconds)

  if (seconds < 60) return language.t("sidebar.inbox.time.now")

  if (seconds < 3600) return language.plural("sidebar.inbox.elapsed.minutes", Math.floor(seconds / 60))

  if (seconds < 86_400) return language.plural("sidebar.inbox.elapsed.hours", Math.floor(seconds / 3600))

  return language.plural("sidebar.inbox.elapsed.days", Math.floor(seconds / 86_400))
}

/**
 * The inbox's clock: it ticks every minute, and every second while `fast` holds, so a working row can count seconds.
 * Readers take `now(working)`, so idle rows rerun only on the minute.
 */
export function createElapsedClock(fast: Accessor<boolean>) {
  const [clock, setClock] = createStore({ second: Date.now(), minute: Date.now() })
  const timer = setInterval(() => setClock("minute", Date.now()), 60_000)
  onCleanup(() => clearInterval(timer))

  createEffect(() => {
    if (!fast()) return
    setClock("second", Date.now())
    const interval = setInterval(() => setClock("second", Date.now()), 1_000)

    onCleanup(() => clearInterval(interval))
  })

  return { now: (working: boolean) => (working ? clock.second : clock.minute) }
}

/** When a session last did something: the start of its current run, else when it went idle or changed. */
export function sessionActivitySince(session: Pick<SessionInfo, "time">, working: boolean) {
  return (working ? workingSince(session) : undefined) ?? session.time.idle ?? session.time.updated
}

type SessionAgeClock = ReturnType<typeof createElapsedClock> & { working: (on: Accessor<boolean>) => void }

const SessionAgeContext = createContext<SessionAgeClock>()

/** Gives the rows inside it an age label; one clock serves them all and ticks by the second only while one works. */
export function SessionAgeProvider(props: { children: JSX.Element }) {
  const [working, setWorking] = createStore({ count: 0 })
  const clock = createElapsedClock(() => working.count > 0)

  const value: SessionAgeClock = {
    ...clock,
    working: (on) =>
      createEffect(() => {
        if (!on()) return
        setWorking("count", (count) => count + 1)
        onCleanup(() => setWorking("count", (count) => count - 1))
      }),
  }

  return <SessionAgeContext.Provider value={value}>{props.children}</SessionAgeContext.Provider>
}

/** Whether rows here show their age, so they can make room for it. */
export function useSessionAgeShown() {
  return !!useContext(SessionAgeContext)
}

/** A row's right-aligned age. Renders nothing outside a SessionAgeProvider; only its text changes on a tick. */
export function SessionAge(props: { session: SessionInfo; working: boolean; class?: string }) {
  const clock = useContext(SessionAgeContext)
  const language = useLanguage()

  return (
    <Show when={clock}>
      {(clock) => {
        clock().working(() => props.working)

        return (
          <span
            data-slot="session-age"
            class={`shrink-0 text-[11px] leading-[var(--line-height-compact)] text-v2-text-text-faint tabular-nums [font-weight:400] ${props.class ?? ""}`}
          >
            {elapsedLabel(language, {
              since: sessionActivitySince(props.session, props.working),
              now: clock().now(props.working),
              working: props.working,
            })}
          </span>
        )
      }}
    </Show>
  )
}
