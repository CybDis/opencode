import { Schema } from "effect"
import { createEffect, createMemo, For, onCleanup, Show, type JSX } from "solid-js"
import { createStore } from "solid-js/store"
import { useQueries } from "@tanstack/solid-query"
import type { SessionInfo } from "@opencode/client/promise"
import { Icon } from "@opencode/ui/icon"
import { IconButton } from "@opencode/ui/icon-button"
import { Menu } from "@opencode/ui/menu"
import { displayName } from "@opencode/ui/project-avatar"
import { homeSessionsQuery } from "@/home/sessions/queries"
import { useLanguage } from "@/runtime/i18n/language"
import { Persistence } from "@/runtime/persistence/schema"
import { Persist, persisted } from "@/runtime/persistence/storage"
import { ServerConnection, useServers } from "@/runtime/server/registry"
import { useGlobal, type ServerCtx } from "@/runtime/server/runtime"
import type { Project } from "@/runtime/server/types"
import { projectSettingsKey, useSettings } from "@/settings/model"
import { useSettingsSurface } from "@/settings/surface"
import { sessionStatus } from "@/shell/layout/project-avatar-state"
import { ProjectIcon } from "@/shell/layout/project-icon"
import { createProjectSessionActions } from "@/shell/tabs/project-sessions"
import { tabKey, useTabs, type SessionTab, type Tab } from "@/shell/tabs/tabs"
import { ArchiveSessionMenuItem, ProjectSessionRow } from "./project-session-row"
import { isSidebarSessionActivity, mergeSidebarSessions } from "./sidebar-sessions"
import type { SubagentDisclosure } from "./tab-nav"
import type { TabStripLeading, TabStripSection } from "./tab-strip"
import { SessionAgeProvider, sessionActivitySince } from "./session-age"
import { workingSince } from "./inbox-working"
import { archivedSessionsQuery } from "./inbox-model"
import { mergeRootSessionIndex } from "@/runtime/server/session-index"
import { SidebarViewMenu } from "./sidebar-view-menu"
import { useDragDropMonitor, useDragOperation, useDraggable, useDroppable } from "@dnd-kit/solid"
import {
  SIDEBAR_GROUPINGS,
  SIDEBAR_ORDERINGS,
  moveProject,
  sessionCollapseKey,
  sidebarView,
  withNewProjects,
  type SidebarFilterKind,
  type SidebarFilters,
  type SidebarGroup,
  type SidebarRow,
  type SidebarStatus,
  type SidebarViewState,
} from "./sidebar-view"
import "./tab-nav.css"

const ViewState = Persistence.struct({
  grouping: Schema.Literals(SIDEBAR_GROUPINGS),
  ordering: Schema.Literals(SIDEBAR_ORDERINGS),
  show: Persistence.struct({
    recent: Schema.Boolean,
    subagents: Schema.Boolean,
    serverLabels: Schema.Boolean,
  }),
  collapsed: Persistence.record(Schema.Boolean),
  projectOrder: Persistence.array(Schema.String),
})

const DEFAULT_VIEW: typeof ViewState.Type = {
  grouping: "project",
  ordering: "manual",
  show: { recent: true, subagents: false, serverLabels: true },
  collapsed: {},
  projectOrder: [],
}

/** Customize's saved Show subagents choice, for New navigation's first-enable seeding. */
export function createCustomizedSubagents() {
  const [view] = persisted(Persist.global("sidebar.view"), ViewState, DEFAULT_VIEW)

  return () => view.show.subagents
}

type Row = SidebarRow & {
  conn: ServerConnection.Any | undefined
  tab: Tab | undefined
  session: SessionInfo | undefined
  project: Project | undefined
}

type SectionFooter = { type: "group" | "row" | "empty"; key: string }

type SectionPlan = {
  key: string
  tabs: Tab[]
  /** The key of the group the header shows. */
  header: string | undefined
  hideAvatars: boolean
  footer: SectionFooter | undefined
}

function sameList<T>(a: readonly T[] | undefined, b: readonly T[] | undefined) {
  return a === b || (!!a && !!b && a.length === b.length && a.every((item, index) => item === b[index]))
}

function samePlans(a: SectionPlan[], b: SectionPlan[]) {
  return (
    a.length === b.length &&
    a.every((plan, index) => {
      const other = b[index]

      return (
        plan.key === other.key &&
        plan.header === other.header &&
        plan.hideAvatars === other.hideAvatars &&
        plan.footer?.type === other.footer?.type &&
        plan.footer?.key === other.footer?.key &&
        sameList(plan.tabs, other.tabs)
      )
    })
  )
}

export type SidebarStripGrouping = {
  sections: TabStripSection[]
  tabFooter?: (tab: Tab) => JSX.Element | undefined
  /** False while a subagent row below the tab is the shown session, and so carries the highlight instead. */
  tabHighlighted?: (tab: SessionTab) => boolean
  /** Runs before a clicked tab is selected. */
  onTabNavigate?: (tab: Tab) => void
  tabLabel?: (tab: Tab) => string | undefined
  tabMenu?: (tab: SessionTab) => JSX.Element
  tabDisclosure?: (tab: SessionTab) => SubagentDisclosure | undefined
  tabMuted?: (tab: SessionTab) => boolean
  leading?: TabStripLeading
}

/** The "Customize" vertical sidebar: open tabs and recent sessions from every server, grouped, sorted and filtered. */
export function SidebarCustomized(props: Parameters<typeof CustomizedSidebarView>[0]) {
  // Rows render from headers and footers built in the view's own memos, so the age clock must sit above the view.
  return (
    <SessionAgeProvider>
      <CustomizedSidebarView {...props} />
    </SessionAgeProvider>
  )
}

function CustomizedSidebarView(props: {
  currentTab: Tab | undefined
  onNewSession: () => void
  children: (strip: SidebarStripGrouping) => JSX.Element
}) {
  const language = useLanguage()

  const global = useGlobal()

  const servers = useServers()

  const settings = useSettings()

  const tabs = useTabs()

  const actions = createProjectSessionActions()

  const settingsSurface = useSettingsSurface()

  createSidebarActivityListener()

  const [view, setView, , viewReady] = persisted(Persist.global("sidebar.view"), ViewState, DEFAULT_VIEW)

  // Filters narrow the list for this window only; they reset on reload.
  const [local, setLocal] = createStore<{ filters: SidebarFilters; windowFocused: boolean }>({
    filters: { status: [], server: [], project: [] },
    windowFocused: document.hasFocus(),
  })

  // An inactive macOS window gets no hover, so the project row actions would stay hidden until a
  // first click focuses the window. Show them while the window is inactive so one click reaches them.
  const syncWindowFocus = () => setLocal("windowFocused", document.hasFocus())
  window.addEventListener("focus", syncWindowFocus)
  window.addEventListener("blur", syncWindowFocus)
  onCleanup(() => {
    window.removeEventListener("focus", syncWindowFocus)
    window.removeEventListener("blur", syncWindowFocus)
  })

  const connected = createMemo(() =>
    servers.visible.filter((conn) => {
      const ctx = global.serverCtx(ServerConnection.key(conn))

      return ctx?.sdk.connection.status() === "connected"
    }),
  )

  const connOf = (server: string) => global.servers.list().find((conn) => ServerConnection.key(conn) === server)

  const ctxOf = (server: string) => {
    const conn = connOf(server)

    return conn ? global.serverCtx(ServerConnection.key(conn)) : undefined
  }

  const recentQueries = useQueries(() => ({
    queries: connected().map((conn) => homeSessionsQuery(conn, ctxOf(ServerConnection.key(conn)))),
  }))

  const showArchived = () => local.filters.status.includes("archived")

  // Archived sessions load only while the status filter selects them, from the inbox's query.
  const archivedQueries = useQueries(() => ({
    queries: connected().map((conn) => archivedSessionsQuery(conn, ctxOf(ServerConnection.key(conn)), showArchived())),
  }))

  // Server groupings only separate anything once a second server is added; the saved choice returns with it.
  const grouping = () =>
    servers.visible.length > 1 || (view.grouping !== "server" && view.grouping !== "server-project")
      ? view.grouping
      : "project"

  const state = (): SidebarViewState => ({
    grouping: grouping(),
    ordering: view.ordering,
    show: view.show,
    filters: local.filters,
    collapsed: view.collapsed,
    projectOrder: view.projectOrder,
  })

  // Status is the one per-row read that walks the whole session store, so only work it out when it changes the view.
  const needsStatus = () => view.ordering === "attention" || local.filters.status.length > 0

  const status = (ctx: ServerCtx | undefined, session: SessionInfo | undefined): SidebarStatus => {
    if (!ctx || !session || !needsStatus()) return "idle"

    return sessionStatus(ctx, session.id, {
      root: !session.parentID,
      autoApprove: settings.permissions.autoApproves(projectSettingsKey(ctx.sdk.scope, session.projectID)),
      snapshot: session,
    })
  }

  const sessionRowKey = (server: string, sessionID: string) => `${server}\u0000${sessionID}`

  // Rows sort by the time their age shows: the current run's start, else when the session went idle or changed.
  const activity = (session: SessionInfo) => workingSince(session) ?? sessionActivitySince(session, false)

  // A tab remembers the subagent it shows. With a row of its own, that subagent is the current session, not the tab's.
  const shownSubagent = (tab: Tab) => {
    if (!view.show.subagents || tab.type !== "session" || !tab.routeSessionId) return
    const session = ctxOf(tab.server)?.data.session.get(tab.routeSessionId)

    return session?.parentID && session.time.archived === undefined ? session.id : undefined
  }

  const rows = createMemo<Row[]>(() => {
    const current = props.currentTab

    const shown = current?.type === "session" ? (shownSubagent(current) ?? current.sessionId) : undefined

    const isActive = (server: string, sessionID: string) => current?.server === server && shown === sessionID

    const openRows = tabs.visible.map((tab, order): Row => {
      const ctx = ctxOf(tab.server)

      if (tab.type === "draft") {
        return {
          key: tabKey(tab),
          server: tab.server,
          projectID: ctx?.projects.forDirectory(tab.directory)?.id,
          project: ctx?.projects.forDirectory(tab.directory),
          open: true,
          active: current === tab,
          parentKey: undefined,
          archived: false,
          status: "idle",
          // A new session is the newest row there is, so it shows first under every ordering.
          updated: Number.MAX_SAFE_INTEGER,
          created: Number.MAX_SAFE_INTEGER,
          order,
          conn: connOf(tab.server),
          tab,
          session: undefined,
        }
      }

      const session = ctx?.data.session.get(tab.sessionId)

      const directory = session?.location.directory ?? tabs.info[tabKey(tab)]?.directory

      const project = session
        ? ctx?.projects.forSession(session)
        : directory
          ? ctx?.projects.forDirectory(directory)
          : undefined

      return {
        key: sessionRowKey(tab.server, tab.sessionId),
        server: tab.server,
        projectID: project?.id,
        project,
        open: true,
        active: isActive(tab.server, tab.sessionId),
        // A previewed or kept subagent stays under its parent instead of reading as a session of its own.
        parentKey:
          view.show.subagents && session?.parentID ? sessionRowKey(tab.server, session.parentID) : undefined,
        archived: session?.time.archived !== undefined,
        status: status(ctx, session),
        updated: session ? activity(session) : 0,
        created: session?.time.created ?? 0,
        order,
        conn: connOf(tab.server),
        tab,
        session,
      }
    })

    const openKeys = new Set(openRows.map((row) => row.key))

    const sessionRows = connected().flatMap((conn, index) => {
      const server = ServerConnection.key(conn)

      const ctx = ctxOf(server)

      if (!ctx) return []
      const recent = recentQueries[index]?.data?.() ?? []

      // A closed project's recent sessions stay out of the list until it is used again.
      const closed = new Set(ctx.projects.closed())

      const archived = showArchived() ? (archivedQueries[index]?.data?.() ?? []) : []

      // `apply` drops sessions being deleted or already deleted and projects live archive events onto cached indexes.
      const indexed = showArchived()
        ? ctx.data.session.apply(mergeRootSessionIndex([...recent, ...archived], ctx.data.session.known()))
        : ctx.data.session
            .apply(mergeSidebarSessions(recent, ctx.data.session.known()))
            .filter((session) => session.time.archived === undefined)

      const children = view.show.subagents
        ? ctx.data.session.list().filter((session) => !!session.parentID && session.time.archived === undefined)
        : []

      return [...indexed, ...children].flatMap((session): Row[] => {
        const key = sessionRowKey(server, session.id)

        if (openKeys.has(key)) return []
        const project = ctx.projects.forSession(session)

        if (project && closed.has(project.id) && !isActive(server, session.id)) return []

        return [
          {
            key,
            server,
            projectID: project?.id,
            project,
            open: false,
            active: isActive(server, session.id),
            parentKey: session.parentID ? sessionRowKey(server, session.parentID) : undefined,
            archived: session.time.archived !== undefined,
            status: status(ctx, session),
            updated: activity(session),
            created: session.time.created,
            order: 0,
            conn,
            tab: undefined,
            session,
          },
        ]
      })
    })

    return [...openRows, ...sessionRows]
  })

  // Projects in use on this client keep their group while they have no session to show, so a new session can start there.
  const usedProjects = createMemo(() =>
    connected().flatMap((conn) => {
      const server = ServerConnection.key(conn)

      return (ctxOf(server)?.projects.used() ?? []).map((project) => ({ id: project.id, server }))
    }),
  )

  const result = createMemo(() => sidebarView(rows(), state(), usedProjects()))

  const groups = createMemo(() => result().groups.flatMap((group) => [group, ...(group.children ?? [])]))

  const visibleRows = () => groups().flatMap((group) => group.rows)

  // Every connected server has listed its projects and sessions, so a project missing from the saved order is new
  // rather than late. Before that, unsaved projects show first in their current order, which saving then keeps.
  const loaded = () =>
    viewReady() &&
    connected().length > 0 &&
    connected().every(
      (conn, index) => !!ctxOf(ServerConnection.key(conn))?.sync.project.ready() && !!recentQueries[index]?.isSuccess,
    )

  // A project shown for the first time joins the saved order in front; projects not shown keep their place.
  createEffect(() => {
    if (!loaded()) return

    const shown = groups().flatMap((group) =>
      group.kind === "project" &&
      group.id !== "other" &&
      (group.rows.length === 0 || group.rows.some((row) => !row.archived))
        ? [group.id]
        : [],
    )

    const next = withNewProjects(view.projectOrder, shown)

    if (next !== view.projectOrder) setView("projectOrder", [...next])
  })

  // A project that spans servers takes its name and icon from the current server's copy when there is one.
  const projectLabels = createMemo(() => {
    const byID = new Map<string, Project>()

    servers.visible.forEach((conn) => {
      ctxOf(ServerConnection.key(conn))
        ?.projects.list()
        .forEach((project) => {
          if (!byID.has(project.id) || servers.current(conn)) byID.set(project.id, project)
        })
    })

    return byID
  })

  const serverOptions = () =>
    servers.visible.map((conn) => ({ key: ServerConnection.key(conn), label: servers.label(conn) }))

  const projectOptions = () =>
    [...projectLabels().values()].map((project) => ({ id: project.id, label: displayName(project) }))

  const showLabel = (row: Row, group: SidebarGroup<Row> | undefined) => {
    if (!view.show.serverLabels || !row.conn) return

    if (group && group.kind !== "all" && !group.spansServers) return

    return servers.tag(row.conn)
  }

  const rowByKey = createMemo(() => new Map(visibleRows().map((row) => [row.key, row])))

  const groupByKey = createMemo(() => new Map(groups().map((group) => [group.key, group])))

  const groupByRow = createMemo(
    () => new Map(groups().flatMap((group) => group.rows.map((row) => [row.key, group] as const))),
  )

  const groupOf = (key: string) => groupByRow().get(key)

  // Every row whose top-level ancestor is an open tab renders under that tab; the rest render in the group's footer.
  const anchorOf = (row: Row, byKey: Map<string, Row>): Row => {
    const parent = row.parentKey ? byKey.get(row.parentKey) : undefined

    return parent ? anchorOf(parent, byKey) : row
  }

  const depthOf = (row: Row, byKey: Map<string, Row>): number => {
    const parent = row.parentKey ? byKey.get(row.parentKey) : undefined

    return parent ? depthOf(parent, byKey) + 1 : 0
  }

  const openSession = (row: Row) => {
    if (!row.conn || !row.session) return
    actions.openProjectSession(row.conn, row.project?.worktree ?? row.session.location.directory, row.session, {
      preview: true,
    })
  }

  // Rows outside a project group carry their project's avatar, as open tabs always do; subagents follow their parent.
  const avatarOf = (row: Row, group: SidebarGroup<Row> | undefined) => {
    if (group?.kind === "project" || row.parentKey || !row.projectID) return

    return projectLabels().get(row.projectID) ?? row.project
  }

  // A session with visible subagent rows folds them away; the fold is saved with the rest of the view.
  const disclosureOf = (key: string): SubagentDisclosure | undefined => {
    if (!result().parents.has(key)) return
    const collapseKey = sessionCollapseKey(key)

    return {
      expanded: !view.collapsed[collapseKey],
      count: result().subagents.get(key) ?? 0,
      onToggle: () => setView("collapsed", collapseKey, !view.collapsed[collapseKey]),
    }
  }

  // Rows render from their key and read the live row, so a session update changes props in place instead of rebuilding them.
  function SessionRowItem(rowProps: { rowKey: string; flat?: boolean }) {
    const row = () => rowByKey().get(rowProps.rowKey)

    const item = () => {
      const value = row()

      return value?.session && value.conn ? { row: value, session: value.session, conn: value.conn } : undefined
    }

    const group = () => groupOf(rowProps.rowKey)

    return (
      <Show when={item()}>
        {(value) => (
          <ProjectSessionRow
            server={ServerConnection.key(value().conn)}
            session={value().session}
            openTab={false}
            active={value().row.active}
            label={showLabel(value().row, group())}
            depth={rowProps.flat ? 0 : depthOf(value().row, rowByKey())}
            project={avatarOf(value().row, group())}
            disclosure={disclosureOf(rowProps.rowKey)}
            onOpen={() => openSession(value().row)}
          />
        )}
      </Show>
    )
  }

  // A collapsed group keeps the current session visible below its header.
  const activeRecent = (group: SidebarGroup<Row>): SectionFooter | undefined => {
    const row = group.rows.find((item) => item.active && !item.open)

    return row ? { type: "row", key: row.key } : undefined
  }

  // An open group renders its rows in their sorted order. The strip draws tabs before a section's footer, so the group
  // splits into one section per run of open tabs and the rows after them; the first section carries the header.
  // Subagents of an open tab render under that tab.
  const segments = createMemo(() =>
    groups().reduce((out, group) => {
      if (group.children || group.collapsed) return out
      const list: { key: string; tabs: Tab[]; rows: string[] }[] = [{ key: group.key, tabs: [], rows: [] }]

      group.rows.forEach((row) => {
        const anchor = anchorOf(row, rowByKey())

        if (!anchor.open) return list[list.length - 1].rows.push(row.key)

        if (anchor !== row || !row.tab) return
        const last = list[list.length - 1]

        if (last.rows.length > 0) return list.push({ key: `${group.key}#${list.length}`, tabs: [row.tab], rows: [] })
        last.tabs.push(row.tab)
      })

      return out.set(group.key, list)
    }, new Map<string, { key: string; tabs: Tab[]; rows: string[] }[]>()),
  )

  const segmentRows = createMemo(
    () => new Map([...segments().values()].flatMap((list) => list.map((item) => [item.key, item.rows] as const))),
  )

  function SegmentFooter(footerProps: { segmentKey: string }) {
    const keys = createMemo(() => segmentRows().get(footerProps.segmentKey), undefined, { equals: sameList })

    return <For each={keys()}>{(key) => <SessionRowItem rowKey={key} />}</For>
  }

  const leafPlan = (group: SidebarGroup<Row>): SectionPlan[] => {
    const header = group.kind === "all" ? undefined : group.key
    const hideAvatars = group.kind === "project"

    if (group.collapsed)
      return [
        {
          key: group.key,
          tabs: group.rows.flatMap((row) => (row.open && row.tab && row.active ? [row.tab] : [])),
          header,
          hideAvatars,
          footer: activeRecent(group),
        },
      ]

    // An open project with nothing to show says so, so opening and closing it always shows a change.
    if (group.kind === "project" && group.rows.length === 0)
      return [{ key: group.key, tabs: [], header, hideAvatars, footer: { type: "empty", key: group.key } }]

    return (segments().get(group.key) ?? [{ key: group.key, tabs: [], rows: [] }]).map((item, index) => ({
      key: item.key,
      tabs: item.tabs,
      header: index === 0 ? header : undefined,
      hideAvatars,
      footer: item.rows.length > 0 ? { type: "group", key: item.key } : undefined,
    }))
  }

  // Only the shape of the sidebar lives here. Headers and footers read their data live, so a session update that
  // leaves the shape alone keeps every header and row mounted, with its hover, focus, menus and dialogs.
  const plans = createMemo(
    () =>
      result().groups.flatMap((group): SectionPlan[] => {
        if (!group.children) return leafPlan(group)

        // Server → Project keeps every row at one inset: the server reads as a section label above its projects.
        if (!group.collapsed)
          return [
            { key: group.key, tabs: [], header: group.key, hideAvatars: false, footer: undefined },
            ...group.children.flatMap(leafPlan),
          ]

        const active = group.children.find((child) => child.rows.some((row) => row.active))

        return [
          {
            key: group.key,
            tabs: active ? active.rows.flatMap((row) => (row.active && row.open && row.tab ? [row.tab] : [])) : [],
            header: group.key,
            hideAvatars: false,
            footer: active ? activeRecent(active) : undefined,
          },
        ]
      }),
    undefined,
    { equals: samePlans },
  )

  const sections = createMemo(() =>
    plans().map(
      (plan): TabStripSection => ({
        key: plan.key,
        tabs: plan.tabs,
        // Built where the strip renders it, so a project header can join the strip's drag and drop.
        header: plan.header ? headerOf(plan.header) : undefined,
        hideAvatars: plan.hideAvatars,
        footer:
          plan.footer?.type === "group" ? (
            <SegmentFooter segmentKey={plan.footer.key} />
          ) : plan.footer?.type === "empty" ? (
            <div
              data-slot="sidebar-group-empty"
              class="flex h-7 shrink-0 items-center ps-8 pe-2 text-[13px] leading-[var(--line-height-compact)] font-medium text-v2-text-text-faint select-none"
            >
              {language.t("navigation.empty.title")}
            </div>
          ) : plan.footer ? (
            <SessionRowItem rowKey={plan.footer.key} flat />
          ) : undefined,
      }),
    ),
  )

  // Row keys of the sessions that render under each open tab (its subagents).
  const tabChildren = createMemo(
    () => {
      const out = new Map<string, string[]>()

      result().groups.forEach((parent) => {
        if (parent.collapsed) return
        ;(parent.children ?? [parent]).forEach((group) => {
          if (group.collapsed) return

          group.rows.forEach((row) => {
            const anchor = anchorOf(row, rowByKey())

            if (anchor !== row && anchor.open) out.set(anchor.key, [...(out.get(anchor.key) ?? []), row.key])
          })
        })
      })

      return out
    },
    undefined,
    { equals: (a, b) => a.size === b.size && [...a].every(([key, keys]) => sameList(keys, b.get(key))) },
  )

  const tabFooter = (tab: Tab) => {
    if (tab.type !== "session") return

    const children = createMemo(() => tabChildren().get(sessionRowKey(tab.server, tab.sessionId)), undefined, {
      equals: sameList,
    })

    if (!children()) return

    return <For each={children()}>{(key) => <SessionRowItem rowKey={key} />}</For>
  }

  const tabLabel = (tab: Tab) => {
    const key = tab.type === "session" ? sessionRowKey(tab.server, tab.sessionId) : tabKey(tab)

    const row = rows().find((item) => item.key === key)

    return row ? showLabel(row, groupOf(key)) : undefined
  }

  const tabDisclosure = (tab: SessionTab) => disclosureOf(sessionRowKey(tab.server, tab.sessionId))

  const tabMenu = (tab: SessionTab) => (
    <ArchiveSessionMenuItem server={tab.server} session={ctxOf(tab.server)?.data.session.get(tab.sessionId)} />
  )

  function GroupHeader(headerProps: { groupKey: string }) {
    return <Show when={groupByKey().get(headerProps.groupKey)}>{(group) => <GroupHeaderView group={group()} />}</Show>
  }

  // A declaration, since the sections memo above runs before this line.
  function headerOf(groupKey: string) {
    return () => <GroupHeader groupKey={groupKey} />
  }

  // The project groups a header can move among, by group key: all of them, or one server's under Server → Project.
  // Other stays last and moves with none.
  const projectScopes = createMemo(() => {
    const scopes =
      grouping() === "server-project" ? result().groups.map((group) => group.children ?? []) : [result().groups]

    return new Map(
      scopes.flatMap((list) => {
        const movable = list.filter((group) => group.kind === "project" && group.id !== "other")
        const ids = movable.map((group) => group.id)

        return movable.map((group) => [group.key, ids] as const)
      }),
    )
  })

  // Moves a project group to where another stands in its scope: after it when moving down, before it when moving up.
  const moveGroup = (groupKey: string, targetKey: string) => {
    const scope = projectScopes().get(groupKey)

    const source = groupByKey().get(groupKey)?.id

    const target = groupByKey().get(targetKey)?.id

    if (!scope || !source || !target || source === target || !scope.includes(target)) return
    const from = scope.indexOf(source)
    const to = scope.indexOf(target)
    const rest = scope.filter((id) => id !== source)
    const before = from < to ? rest[rest.indexOf(target) + 1] : target
    setView("projectOrder", [...moveProject(view.projectOrder, scope, source, before)])
  }

  const moveGroupBy = (groupKey: string, step: -1 | 1) => {
    const scope = projectScopes().get(groupKey)

    const id = groupByKey().get(groupKey)?.id

    if (!scope || !id) return
    const neighbour = scope[scope.indexOf(id) + step]

    const target = [...projectScopes().keys()].find(
      (key) => groupByKey().get(key)?.id === neighbour && projectScopes().get(key) === scope,
    )

    if (target) moveGroup(groupKey, target)
  }

  function GroupHeaderView(headerProps: { group: SidebarGroup<Row> }) {
    const group = () => headerProps.group

    const dragID = () => `sidebar-group:${group().key}`

    // Headers drag among the headers of their own scope only; tabs and other scopes neither take nor give drops.
    const dragType = () => `sidebar-groups:${group().server ?? ""}`

    const scope = () => projectScopes().get(group().key)

    const draggable = useDraggable({
      get id() {
        return dragID()
      },
      get type() {
        return dragType()
      },
      get disabled() {
        return !scope()
      },
    })

    const droppable = useDroppable({
      get id() {
        return dragID()
      },
      get accept() {
        return dragType()
      },
      get disabled() {
        return !scope() || draggable.isDragSource()
      },
    })

    const operation = useDragOperation()

    // The line shows where the dragged project lands: below this header when it comes from above, otherwise above it.
    const dropEdge = () => {
      if (!droppable.isDropTarget()) return
      const source = String(operation.source()?.id ?? "").slice("sidebar-group:".length)
      const order = scope() ?? []

      return order.indexOf(groupByKey().get(source)?.id ?? "") < order.indexOf(group().id) ? "end" : "start"
    }

    useDragDropMonitor({
      onDragEnd(event) {
        const source = String(event.operation.source?.id ?? "")
        const target = String(event.operation.target?.id ?? "")

        if (event.canceled || source !== dragID() || !target.startsWith("sidebar-group:")) return
        moveGroup(group().key, target.slice("sidebar-group:".length))
      },
    })

    const section = () => !!group().children

    const project = () => (group().kind === "project" ? projectLabels().get(group().id) : undefined)

    const label = () => {
      if (group().kind === "server") {
        const conn = connOf(group().id)

        return conn ? servers.label(conn) : group().id
      }

      const value = project()

      return value ? displayName(value) : language.t("sidebar.view.other")
    }

    const copy = (conn: ServerConnection.Any) =>
      ctxOf(ServerConnection.key(conn))
        ?.projects.list()
        .find((item) => item.id === group().id)

    const owners = () => connected().filter((conn) => copy(conn))

    // Actions use the project on this group's server, or on the current server when it spans several.
    const owner = () => {
      const server = group().server

      return (server ? connOf(server) : undefined) ?? owners().find(servers.current) ?? owners()[0]
    }

    const newSession = () => {
      const value = project()

      const conn = owner()

      if (value && conn) actions.openProjectNewSession(conn, copy(conn)?.worktree ?? value.worktree)
    }

    const editProject = () => {
      const value = project()

      const conn = owner()

      if (value && conn)
        settingsSurface.openProject({
          server: ServerConnection.key(conn),
          project: copy(conn)?.worktree ?? value.worktree,
        })
    }

    // Closing takes the project off this group's server, or off every server it spans.
    const closeProject = () => {
      const server = group().server

      owners()
        .filter((conn) => !server || ServerConnection.key(conn) === server)
        .forEach((conn) => {
          const value = copy(conn)

          if (value) actions.closeProject(ServerConnection.key(conn), value)
        })
    }

    return (
      <div
        ref={(element) => {
          draggable.ref(element)
          droppable.ref(element)
        }}
        data-slot="sidebar-project-row"
        data-dragging={draggable.isDragSource() ? "" : undefined}
        class="group/sidebar-group relative flex min-w-0 shrink-0 items-center rounded-[6px] pe-1 data-[dragging]:z-20"
        classList={{
          "h-7 hover:bg-v2-overlay-simple-overlay-hover has-[:focus-visible]:bg-v2-overlay-simple-overlay-hover has-[[data-expanded]]:bg-v2-overlay-simple-overlay-hover":
            !section(),
          "h-6 mt-2 first:mt-0": section(),
        }}
        data-sidebar-group={group().key}
        data-collapsed={group().collapsed ? "" : undefined}
        data-window-inactive={local.windowFocused ? undefined : ""}
      >
        <Show when={dropEdge()}>
          {(edge) => (
            <span
              aria-hidden="true"
              data-slot="sidebar-group-drop-line"
              class="pointer-events-none absolute inset-x-1 h-0.5 rounded-full bg-v2-border-border-focus"
              classList={{ "-top-px": edge() === "start", "-bottom-px": edge() === "end" }}
            />
          )}
        </Show>
        <button
          type="button"
          class="flex h-full min-w-0 flex-1 cursor-default items-center gap-2 rounded-[6px] bg-transparent px-2 text-start leading-[var(--line-height-compact)] focus-visible:outline-none"
          classList={{
            "text-[13px] text-v2-text-text-muted [font-weight:440] group-hover/sidebar-group:text-v2-text-text-base focus-visible:text-v2-text-text-base":
              !section(),
            "text-[12px] font-medium text-v2-text-text-faint hover:text-v2-text-text-muted focus-visible:text-v2-text-text-muted":
              section(),
          }}
          aria-expanded={!group().collapsed}
          onClick={() => setView("collapsed", group().key, !view.collapsed[group().key])}
        >
          <span class="flex size-4 shrink-0 items-center justify-center">
            <Show
              when={project()}
              fallback={
                <Icon name={group().kind === "server" ? "server" : "outline-dots"} class="text-v2-icon-icon-muted" />
              }
            >
              {(value) => <ProjectIcon project={value()} />}
            </Show>
          </span>
          {/* The icon always shows; the chevron follows the label on hover, focus and while collapsed. */}
          <span class="flex min-w-0 flex-1 items-center gap-1">
            <span class="min-w-0 truncate" dir="auto">
              {label()}
            </span>
            <span
              data-slot="group-disclosure"
              aria-hidden="true"
              class="flex size-4 shrink-0 items-center justify-center text-v2-icon-icon-muted opacity-0 group-hover/sidebar-group:opacity-100 group-has-[:focus-visible]/sidebar-group:opacity-100 group-data-[collapsed]/sidebar-group:opacity-100"
            >
              <Icon name="chevron-down" size="small" />
            </span>
          </span>
        </button>
        <Show when={project()}>
          <Menu gutter={4} modal={false} placement="bottom-end">
            <Menu.Trigger
              as={IconButton}
              variant="ghost-muted"
              size="small"
              icon={<Icon name="outline-dots" />}
              aria-label={language.t("common.moreOptions")}
              class="hover-reveal shrink-0 group-hover/sidebar-group:opacity-100 group-data-[window-inactive]/sidebar-group:opacity-100 focus-visible:opacity-100 data-[expanded]:opacity-100"
            />
            <Menu.Portal>
              <Menu.Content>
                <Menu.Item onSelect={editProject}>{language.t("dialog.project.edit.title")}</Menu.Item>
                <Show when={scope()}>
                  {(order) => (
                    <>
                      <Menu.Item disabled={order()[0] === group().id} onSelect={() => moveGroupBy(group().key, -1)}>
                        {language.t("sidebar.recent.moveUp")}
                      </Menu.Item>
                      <Menu.Item disabled={order().at(-1) === group().id} onSelect={() => moveGroupBy(group().key, 1)}>
                        {language.t("sidebar.recent.moveDown")}
                      </Menu.Item>
                    </>
                  )}
                </Show>
                <Menu.Separator />
                <Menu.Item onSelect={closeProject}>{language.t("common.close")}</Menu.Item>
              </Menu.Content>
            </Menu.Portal>
          </Menu>
        </Show>
        <span class="relative flex size-5 shrink-0 items-center justify-center">
          <Show when={group().collapsed && group().open > 0}>
            <span
              class="text-[11px] leading-[var(--line-height-compact)] text-v2-text-text-faint"
              classList={{
                "group-hover/sidebar-group:invisible group-data-[window-inactive]/sidebar-group:invisible group-has-[:focus-visible]/sidebar-group:invisible group-has-[[data-expanded]]/sidebar-group:invisible":
                  !!project(),
              }}
            >
              {group().open}
            </span>
          </Show>
          <Show when={project()}>
            <span class="hover-reveal absolute inset-0 flex items-center justify-center group-hover/sidebar-group:opacity-100 group-data-[window-inactive]/sidebar-group:opacity-100 group-has-[[data-expanded]]/sidebar-group:opacity-100 focus-within:opacity-100">
              <IconButton
                icon={<Icon name="edit" />}
                variant="ghost-muted"
                size="small"
                aria-label={language.t("command.session.new")}
                onClick={newSession}
              />
            </span>
          </Show>
        </span>
      </div>
    )
  }

  const toggleFilter = (kind: SidebarFilterKind, value: string, on: boolean) =>
    setLocal("filters", kind, (values: string[]) =>
      on ? [...new Set([...values, value])] : values.filter((item) => item !== value),
    )

  // Row status is only worked out when it changes the view, so read the unread state directly.
  const isUnread = (row: Row) =>
    !!row.session && !!ctxOf(row.server)?.notification.session.unread(row.session.id, row.session)

  // Archived sessions are out of the way, so marking everything read leaves them as they are.
  const markAllRead = () =>
    visibleRows().forEach((row) => {
      if (row.session && !row.archived && isUnread(row))
        ctxOf(row.server)?.notification.session.markViewed(row.session.id)
    })

  const anyUnread = () => visibleRows().some((row) => !row.archived && isUnread(row))

  const filterCount = () => local.filters.status.length + local.filters.server.length + local.filters.project.length

  return (
    <div data-sidebar-customized class="flex min-h-0 flex-1 flex-col [app-region:no-drag]">
      <div class="flex h-7 shrink-0 items-center gap-1.5 ps-2 pe-1">
        <span class="min-w-0 flex-1 truncate text-[13px] leading-[var(--line-height-compact)] font-medium text-v2-text-text-muted">
          {language.t("sidebar.view.sessions")}
        </span>
        <SidebarViewMenu
          state={state()}
          servers={serverOptions()}
          projects={projectOptions()}
          canMarkRead={anyUnread()}
          onGrouping={(value) => setView("grouping", value)}
          onOrdering={(value) => setView("ordering", value)}
          onShow={(key, value) => setView("show", key, value)}
          onFilter={toggleFilter}
          onResetFilters={() => setLocal("filters", { status: [], server: [], project: [] })}
          onMarkRead={markAllRead}
        />
        <IconButton
          icon={<Icon name="plus" />}
          variant="ghost-muted"
          size="small"
          aria-label={language.t("command.session.new")}
          onClick={props.onNewSession}
        />
      </div>
      <div class="flex min-h-0 flex-1 flex-col pt-1">
        {/* A getter keeps the strip and its scroll position mounted; reading sections here would rebuild it on every change. */}
        {props.children({
          get sections() {
            return sections()
          },
          tabFooter,
          tabHighlighted: (tab) => !shownSubagent(tab),
          // The subagent has its own row, so the tab's row leads back to its own session.
          onTabNavigate: (tab) => {
            if (tab.type === "session" && shownSubagent(tab)) tabs.rememberSessionRoute(tab, tab.sessionId)
          },
          tabLabel,
          tabMenu,
          tabDisclosure,
        })}
        <Show when={filterCount() > 0 && !visibleRows().some((row) => !row.active)}>
          <div class="px-2 py-2 text-12-regular text-v2-text-text-faint">
            {language.t("sidebar.view.noMatch")}{" "}
            <button
              type="button"
              class="underline hover:text-v2-text-text-base"
              onClick={() => setLocal("filters", { status: [], server: [], project: [] })}
            >
              {language.t("sidebar.view.resetFilters")}
            </button>
          </div>
        </Show>
      </div>
    </div>
  )
}

/** Tracks session activity on every server, and keeps a preview tab once its session does something. */
function createSidebarActivityListener() {
  const tabs = useTabs()

  const global = useGlobal()

  // Keep a preview tab once its session shows activity. Ordering comes from the shared data layer, so this listener
  // only decides when a preview has become worth keeping.
  createEffect(() => {
    global.servers.list().forEach((conn) => {
      const server = ServerConnection.key(conn)
      const ctx = global.serverCtx(server)

      if (!ctx) return
      onCleanup(
        ctx.data.listen(({ details }) => {
          if (!isSidebarSessionActivity(details)) return
          const sessionID = details.data.sessionID
          const preview = tabs.preview()

          if (
            preview?.server === server &&
            (preview.sessionId === sessionID || preview.sessionId === ctx.data.session.root(sessionID))
          )
            tabs.keepPreview()
        }),
      )
    })
  })
}
