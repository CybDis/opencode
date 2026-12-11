export type SidebarGrouping = "none" | "project" | "server-project" | "server"

export type SidebarOrdering = "manual" | "updated" | "created" | "attention"

export type SidebarStatus = "input" | "failed" | "unread" | "running" | "idle"

export type SidebarShow = { recent: boolean; subagents: boolean; serverLabels: boolean }

export type SidebarShowKey = keyof SidebarShow

/** A status filter value: a row status, or "archived" for archived sessions, which no other value shows. */
export type SidebarStatusFilter = SidebarStatus | "archived"

/** A `project` value of "none" matches rows without a project. */
export type SidebarFilters = { status: SidebarStatusFilter[]; server: string[]; project: string[] }

export type SidebarFilterKind = keyof SidebarFilters

export type SidebarViewState = {
  grouping: SidebarGrouping
  ordering: SidebarOrdering
  show: SidebarShow
  filters: SidebarFilters
  collapsed: Record<string, boolean>
  /** Saved project order; a project not in it is new and goes first. Sort by applies within a group only. */
  projectOrder: readonly string[]
}

export type SidebarRow = {
  key: string
  server: string
  projectID: string | undefined
  /** An open tab, as opposed to a recent or subagent session. */
  open: boolean
  active: boolean
  /** The row key of the parent session, for subagent rows. */
  parentKey: string | undefined
  /** An archived session: shown only while the status filter selects "archived". */
  archived: boolean
  status: SidebarStatus
  updated: number
  created: number
  /** Position in the saved tab order, for open rows. */
  order: number
}

export type SidebarGroup<R extends SidebarRow> = {
  key: string
  kind: "all" | "project" | "server"
  /** The project ID, "other", the server key, or "all". */
  id: string
  /** The server of a server group, or of a project group nested in one. */
  server: string | undefined
  collapsed: boolean
  /** Open top-level rows in the group, including nested groups. */
  open: number
  /** Leaf groups: sorted rows, subagents right after their parent. Server → Project parents: empty. */
  rows: R[]
  /** A project group whose rows come from more than one server. */
  spansServers: boolean
  children: SidebarGroup<R>[] | undefined
}

export type SidebarView<R extends SidebarRow> = {
  groups: SidebarGroup<R>[]
  /**
   * Keys of the rows whose subagent rows can show, and so can be expanded or collapsed. A collapsed group shows none,
   * even below the current session it keeps visible.
   */
  parents: Set<string>
  /** How many subagent rows each parent row has, folded or not. */
  subagents: Map<string, number>
}

/** The `collapsed` key that folds a session's subagent rows away. */
export function sessionCollapseKey(rowKey: string) {
  return `session:${rowKey}`
}

export const SIDEBAR_STATUSES: readonly SidebarStatusFilter[] = [
  "running",
  "input",
  "unread",
  "failed",
  "idle",
  "archived",
]

export const SIDEBAR_GROUPINGS: readonly SidebarGrouping[] = ["none", "project", "server-project", "server"]

export const SIDEBAR_ORDERINGS: readonly SidebarOrdering[] = ["manual", "updated", "created", "attention"]

export const SIDEBAR_SHOW_KEYS: readonly SidebarShowKey[] = ["recent", "subagents", "serverLabels"]

/** A project in use on a server, which keeps its group in the sidebar while it has no session to show. */
export type SidebarProject = { id: string; server: string }

export function sidebarView<R extends SidebarRow>(
  rows: readonly R[],
  state: SidebarViewState,
  projects: readonly SidebarProject[] = [],
): SidebarView<R> {
  const kept = keptRows(rows, state)
  const keys = new Set(kept.map((row) => row.key))

  const children = Map.groupBy(
    kept.filter((row) => row.parentKey !== undefined && keys.has(row.parentKey)),
    (row) => row.parentKey,
  )

  const compare = comparator(state.ordering)

  const top = kept
    .filter((row) => row.parentKey === undefined || !keys.has(row.parentKey))
    // Manual keeps the open tabs first, in their saved order; the other orderings mix them in, so opening a row
    // leaves it where it was.
    .toSorted(
      (a, b) => (state.ordering === "manual" ? Number(b.open) - Number(a.open) : 0) || compare(a, b) || byKey(a, b),
    )

  // A collapsed session still shows the branch that leads to the current session, so it stays under its parent.
  const byRow = new Map(kept.map((row) => [row.key, row]))

  const lineage = (row: R | undefined, keys: string[]): string[] =>
    !row || keys.includes(row.key)
      ? keys
      : lineage(row.parentKey ? byRow.get(row.parentKey) : undefined, [...keys, row.key])

  const activePath = new Set(
    lineage(
      kept.find((row) => row.active),
      [],
    ),
  )

  const withChildren = (row: R): R[] => [
    row,
    ...(children.get(row.key) ?? [])
      .filter((child) => !state.collapsed[sessionCollapseKey(row.key)] || activePath.has(child.key))
      .toSorted((a, b) => b.updated - a.updated || byKey(a, b))
      .flatMap(withChildren),
  ]

  const groups = buildGroups(
    top,
    withChildren,
    state,
    projects.filter((project) => isShownEmpty(project, state)),
  )

  const open = groups.flatMap((group) => (group.collapsed ? [] : (group.children ?? [group])))

  return {
    groups,
    parents: new Set(
      open.flatMap((group) =>
        group.collapsed ? [] : group.rows.filter((row) => children.has(row.key)).map((row) => row.key),
      ),
    ),
    subagents: new Map([...children].map(([key, rows]) => [key ?? "", rows.length])),
  }
}

const ATTENTION: Record<SidebarStatus, number> = { input: 0, failed: 1, unread: 2, running: 3, idle: 4 }

function keptRows<R extends SidebarRow>(rows: readonly R[], state: SidebarViewState) {
  const visible = rows.filter((row) => row.active || isVisible(row, state))
  const byKey = new Map(visible.map((row) => [row.key, row]))

  const attached = (row: R): boolean => {
    if (row.active || row.open || row.parentKey === undefined) return true
    const parent = byKey.get(row.parentKey)

    return parent !== undefined && attached(parent)
  }

  return visible.filter(attached)
}

function isVisible(row: SidebarRow, state: SidebarViewState) {
  const filters = state.filters

  // Archived sessions are a status of their own: the filter that selects them shows them over the Recent toggle.
  if (row.archived && !filters.status.includes("archived")) return false

  if (row.parentKey !== undefined && !state.show.subagents) return false

  if (!row.archived && !row.open && row.parentKey === undefined && !state.show.recent) return false

  if (!row.archived && filters.status.length > 0 && !filters.status.includes(row.status)) return false

  if (filters.server.length > 0 && !filters.server.includes(row.server)) return false

  return filters.project.length === 0 || filters.project.includes(row.projectID ?? "none")
}

// A project without sessions to show keeps its group, also under a status filter, unless a server or project filter
// leaves it out.
function isShownEmpty(project: SidebarProject, state: SidebarViewState) {
  const filters = state.filters

  if (filters.server.length > 0 && !filters.server.includes(project.server)) return false

  return filters.project.length === 0 || filters.project.includes(project.id)
}

function comparator(ordering: SidebarOrdering): (a: SidebarRow, b: SidebarRow) => number {
  if (ordering === "manual") return (a, b) => (a.open && b.open ? a.order - b.order : b.updated - a.updated)

  if (ordering === "created") return (a, b) => b.created - a.created

  if (ordering === "attention") return (a, b) => ATTENTION[a.status] - ATTENTION[b.status] || b.updated - a.updated

  return (a, b) => b.updated - a.updated
}

function byKey(a: SidebarRow, b: SidebarRow) {
  if (a.key === b.key) return 0

  return a.key < b.key ? -1 : 1
}

type Bucket<R> = {
  key: string
  kind: SidebarGroup<SidebarRow>["kind"]
  id: string
  server: string | undefined
  rows: R[]
}

function buildGroups<R extends SidebarRow>(
  top: R[],
  withChildren: (row: R) => R[],
  state: SidebarViewState,
  projects: readonly SidebarProject[],
) {
  const collapsed = state.collapsed

  if (state.grouping === "none") {
    return [leaf({ key: "all", kind: "all", id: "all", server: undefined, rows: top }, withChildren, collapsed)]
  }

  if (state.grouping === "project") {
    return projectBuckets(
      top,
      projects.map((project) => project.id),
      "",
      undefined,
      state.projectOrder,
    ).map((bucket) => leaf(bucket, withChildren, collapsed))
  }

  if (state.grouping === "server") {
    return [...Map.groupBy(top, (row) => row.server)].map(([server, rows]) =>
      leaf({ key: `server:${server}`, kind: "server", id: server, server, rows }, withChildren, collapsed),
    )
  }

  // A server whose projects have no sessions to show still lists them, after the servers that have sessions.
  const servers = [...new Set([...top.map((row) => row.server), ...projects.map((project) => project.server)])]

  return servers.map((server): SidebarGroup<R> => {
    const key = `server:${server}`

    const nested = projectBuckets(
      top.filter((row) => row.server === server),
      projects.flatMap((project) => (project.server === server ? [project.id] : [])),
      `${key}/`,
      server,
      state.projectOrder,
    ).map((bucket) => leaf(bucket, withChildren, collapsed))

    return {
      key,
      kind: "server",
      id: server,
      server,
      collapsed: !!collapsed[key],
      open: nested.reduce((sum, group) => sum + group.open, 0),
      rows: [],
      spansServers: false,
      children: nested,
    }
  })
}

/**
 * Project buckets in the saved order, so a group keeps its place whatever its sessions do. Projects missing from it
 * come first in the order their rows first appear; `empty` projects without rows follow theirs with no rows; rows
 * lacking a project go to a trailing "other" bucket.
 */
function projectBuckets<R extends SidebarRow>(
  rows: R[],
  empty: readonly string[],
  prefix: string,
  server: string | undefined,
  order: readonly string[],
): Bucket<R>[] {
  const rank = new Map(order.map((id, index) => [id, index]))

  const place = (projectID: string | undefined) =>
    projectID === undefined ? Number.POSITIVE_INFINITY : (rank.get(projectID) ?? -1)

  const grouped = Map.groupBy(rows, (row) => row.projectID)

  empty.forEach((id) => {
    if (!grouped.has(id)) grouped.set(id, [])
  })

  return [...grouped]
    .toSorted(([a], [b]) => place(a) - place(b))
    .map(([projectID, rows]) => {
      const id = projectID ?? "other"

      return { key: `${prefix}project:${id}`, kind: "project", id, server, rows }
    })
}

function leaf<R extends SidebarRow>(
  bucket: Bucket<R>,
  withChildren: (row: R) => R[],
  collapsed: Record<string, boolean>,
): SidebarGroup<R> {
  const rows = bucket.rows.flatMap(withChildren)

  return {
    ...bucket,
    rows,
    collapsed: !!collapsed[bucket.key],
    open: bucket.rows.filter((row) => row.open).length,
    spansServers: bucket.kind === "project" && new Set(rows.map((row) => row.server)).size > 1,
    children: undefined,
  }
}

/** The saved order with the projects shown but not yet in it put first, in the order they show. */
export function withNewProjects(order: readonly string[], shown: readonly string[]) {
  const known = new Set(order)
  const added = [...new Set(shown)].filter((id) => !known.has(id))

  return added.length === 0 ? order : [...added, ...order]
}

/**
 * Moves `id` to where `before` stands (or to the end of `scope` when `before` is undefined) among the projects of
 * one scope, leaving every other project, shown or not, where it was in the saved order.
 */
export function moveProject(
  order: readonly string[],
  scope: readonly string[],
  id: string,
  before: string | undefined,
) {
  const full = withNewProjects(order, scope)
  const inScope = new Set(scope)
  const next = scope.filter((item) => item !== id)
  const at = before === undefined ? next.length : next.indexOf(before)

  if (at === -1) return order
  next.splice(at, 0, id)
  const slots = full.flatMap((item, index) => (inScope.has(item) ? [index] : []))
  const result = [...full]
  slots.forEach((slot, index) => {
    result[slot] = next[index] ?? result[slot]
  })

  return result
}
