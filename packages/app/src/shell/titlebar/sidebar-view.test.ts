import { describe, expect, test } from "bun:test"
import { moveProject, sidebarView, withNewProjects, type SidebarRow, type SidebarViewState } from "./sidebar-view"

function row(overrides: Partial<SidebarRow> & { key: string }): SidebarRow {
  return {
    server: "a",
    projectID: "p1",
    open: true,
    active: false,
    parentKey: undefined,
    archived: false,
    status: "idle",
    updated: 0,
    created: 0,
    order: 0,
    ...overrides,
  }
}

function state(overrides: Partial<SidebarViewState> = {}): SidebarViewState {
  return {
    grouping: "none",
    ordering: "manual",
    show: { recent: true, subagents: true, serverLabels: false },
    filters: { status: [], server: [], project: [] },
    collapsed: {},
    projectOrder: [],
    ...overrides,
  }
}

const keys = (rows: SidebarRow[], input: SidebarViewState) =>
  sidebarView(rows, input).groups.flatMap((group) => group.rows.map((item) => item.key))

describe("sidebarView", () => {
  const ordering = [
    row({ key: "open-late", order: 2, updated: 50, created: 1, status: "running" }),
    row({ key: "open-early", order: 1, updated: 10, created: 5, status: "failed" }),
    row({ key: "recent-new", open: false, updated: 100, created: 3, status: "input" }),
    row({ key: "recent-old", open: false, updated: 20, created: 9, status: "idle" }),
  ]

  test.each([
    ["manual", ["open-early", "open-late", "recent-new", "recent-old"]],
    ["updated", ["recent-new", "open-late", "recent-old", "open-early"]],
    ["created", ["recent-old", "open-early", "recent-new", "open-late"]],
    ["attention", ["recent-new", "open-early", "open-late", "recent-old"]],
  ] as const)("orders by %s, with open rows first only in manual order", (mode, expected) => {
    expect(keys(ordering, state({ ordering: mode }))).toEqual([...expected])
  })

  test("attention ranks status before recency and breaks ties by updated", () => {
    const rows = [
      row({ key: "idle", status: "idle", updated: 9 }),
      row({ key: "unread-old", status: "unread", updated: 1 }),
      row({ key: "unread-new", status: "unread", updated: 5 }),
      row({ key: "input", status: "input", updated: 0 }),
    ]

    expect(keys(rows, state({ ordering: "attention" }))).toEqual(["input", "unread-new", "unread-old", "idle"])
  })

  test("hides archived open tabs and their subagents but keeps the active one, and leaves them out of the open count", () => {
    const rows = [
      row({ key: "live", order: 0 }),
      row({ key: "archived", archived: true, order: 1 }),
      row({ key: "archived-child", open: false, parentKey: "archived" }),
      row({ key: "archived-active", archived: true, active: true, order: 2 }),
    ]

    const view = sidebarView(rows, state({ collapsed: { "project:p1": true }, grouping: "project" }))
    expect(view.groups.map((group) => [group.open, group.rows.map((item) => item.key)])).toEqual([
      [2, ["live", "archived-active"]],
    ])
  })

  describe("project order", () => {
    const rows = [
      row({ key: "p2-new", projectID: "p2", open: false, updated: 9 }),
      row({ key: "none", projectID: undefined, open: false, updated: 8 }),
      row({ key: "p1-old", projectID: "p1", open: false, updated: 1 }),
      row({ key: "p3", projectID: "p3", open: false, updated: 5 }),
    ]

    const groupIDs = (input: SidebarViewState) => sidebarView(rows, input).groups.map((group) => group.id)

    test("follows the saved order, not the sessions' sort, with new projects first and Other last", () => {
      expect(groupIDs(state({ grouping: "project", ordering: "updated", projectOrder: ["p1", "p2"] }))).toEqual([
        "p3",
        "p1",
        "p2",
        "other",
      ])
    })

    test("orders the projects within each server the same way", () => {
      const nested = sidebarView(
        [
          ...rows,
          row({ key: "b-p2", server: "b", projectID: "p2" }),
          row({ key: "b-p1", server: "b", projectID: "p1" }),
        ],
        state({ grouping: "server-project", ordering: "updated", projectOrder: ["p3", "p1", "p2"] }),
      ).groups

      expect(Object.fromEntries(nested.map((group) => [group.id, group.children?.map((child) => child.id)]))).toEqual({
        a: ["p3", "p1", "p2", "other"],
        b: ["p1", "p2"],
      })
    })

    test("keeps an empty group for a project in use without sessions to show, unless a server or project filter excludes it", () => {
      const used = [
        { id: "p1", server: "a" },
        { id: "idle", server: "a" },
        { id: "idle", server: "b" },
      ]

      const view = (input: SidebarViewState) =>
        sidebarView(rows, input, used).groups.map((group) => [
          group.id,
          group.children?.map((child) => [child.id, child.rows.length]) ?? group.rows.length,
        ])

      expect(view(state({ grouping: "project", projectOrder: ["p1", "idle", "p2"] }))).toEqual([
        ["p3", 1],
        ["p1", 1],
        ["idle", 0],
        ["p2", 1],
        ["other", 1],
      ])
      expect(view(state({ grouping: "server-project", projectOrder: ["idle"] }))).toEqual([
        [
          "a",
          [
            ["p2", 1],
            ["p3", 1],
            ["p1", 1],
            ["idle", 0],
            ["other", 1],
          ],
        ],
        ["b", [["idle", 0]]],
      ])
      expect(view(state({ grouping: "project", filters: { status: ["running"], server: [], project: [] } }))).toEqual([
        ["p1", 0],
        ["idle", 0],
      ])
      expect(
        view(state({ grouping: "project", filters: { status: [], server: [], project: ["p2"] } })).map(([id]) => id),
      ).toEqual(["p2"])
    })

    test("adds the projects shown but not saved yet in front, keeping the rest", () => {
      expect(withNewProjects(["p1", "gone"], ["p2", "p1", "p3"])).toEqual(["p2", "p3", "p1", "gone"])
      const order = ["p1", "gone"]
      expect(withNewProjects(order, ["p1"])).toBe(order)
    })

    test("moves a project among one scope's projects and keeps hidden ones in place", () => {
      const order = ["a", "hidden", "b", "c"]

      expect(moveProject(order, ["a", "b", "c"], "c", "a")).toEqual(["c", "hidden", "a", "b"])
      expect(moveProject(order, ["a", "b", "c"], "a", undefined)).toEqual(["b", "hidden", "c", "a"])
      expect(moveProject(order, ["a", "b"], "b", "missing")).toBe(order)
    })
  })

  describe("the Archived status filter", () => {
    const rows = [
      row({ key: "running", open: false, status: "running", updated: 3 }),
      row({ key: "idle", open: false, updated: 2 }),
      row({ key: "archived", open: false, archived: true, updated: 1 }),
      row({ key: "archived-tab", archived: true, order: 0 }),
    ]

    test.each([
      ["no filter shows everything but archived sessions", [], ["running", "idle"]],
      ["Archived alone shows only archived sessions", ["archived"], ["archived-tab", "archived"]],
      ["Archived adds to other statuses", ["archived", "running"], ["archived-tab", "running", "archived"]],
      ["another status alone leaves archived sessions out", ["idle"], ["idle"]],
    ] as const)("%s", (_, status, expected) => {
      expect(keys(rows, state({ filters: { status: [...status], server: [], project: [] } }))).toEqual([...expected])
    })

    test("shows archived sessions over the Recent toggle, and keeps the server filter", () => {
      const filters = { status: ["archived" as const], server: ["a"], project: [] }

      expect(
        keys(
          [...rows, row({ key: "archived-b", server: "b", open: false, archived: true })],
          state({ filters, show: { recent: false, subagents: true, serverLabels: false } }),
        ),
      ).toEqual(["archived-tab", "archived"])
    })
  })

  describe("collapsed sessions", () => {
    const tree = (active?: string) => [
      row({ key: "parent", order: 0 }),
      row({ key: "child", open: false, parentKey: "parent", updated: 2, active: active === "child" }),
      row({ key: "grandchild", open: false, parentKey: "child", active: active === "grandchild" }),
      row({ key: "sibling", open: false, parentKey: "parent", updated: 1 }),
      row({ key: "other", order: 1 }),
    ]

    test.each([
      ["expanded by default", {}, undefined, ["parent", "child", "grandchild", "sibling", "other"]],
      ["collapsed parent hides every descendant", { "session:parent": true }, undefined, ["parent", "other"]],
      [
        "collapsed nested row hides only its branch",
        { "session:child": true },
        undefined,
        ["parent", "child", "sibling", "other"],
      ],
      [
        "keeps the active grandchild and its ancestors",
        { "session:parent": true, "session:child": true },
        "grandchild",
        ["parent", "child", "grandchild", "other"],
      ],
    ] as const)("%s", (_, collapsed, active, expected) => {
      expect(keys(tree(active), state({ collapsed }))).toEqual([...expected])
    })

    test("reports the shown rows whose subagents can show, whether or not they are folded", () => {
      const folded = sidebarView(tree(), state({ collapsed: { "session:parent": true } }))
      expect([...folded.parents]).toEqual(["parent"])
      // The count includes the subagents a fold hides.
      expect(folded.subagents.get("parent")).toBe(2)
      expect([...sidebarView(tree(), state()).parents].toSorted()).toEqual(["child", "parent"])
      expect(
        sidebarView(tree(), state({ show: { recent: true, subagents: false, serverLabels: false } })).parents.size,
      ).toBe(0)
    })

    // A collapsed group keeps the current session below its header but never shows subagent rows there.
    test.each([
      ["project", { "project:p1": true }],
      ["server-project", { "server:a": true }],
      ["server-project", { "server:a/project:p1": true }],
    ] as const)("offers no fold in a collapsed group (%s, %o)", (grouping, collapsed) => {
      expect(sidebarView(tree("child"), state({ grouping, collapsed })).parents.size).toBe(0)
    })
  })

  test("merges a project across servers in project grouping and splits it per server", () => {
    const rows = [
      row({ key: "a1", server: "a", projectID: "p1", order: 0 }),
      row({ key: "b1", server: "b", projectID: "p1", order: 1 }),
      row({ key: "b-none", server: "b", projectID: undefined, order: 2 }),
      row({ key: "a2", server: "a", projectID: "p2", order: 3 }),
    ]

    const project = sidebarView(rows, state({ grouping: "project" })).groups
    expect(project.map((group) => [group.key, group.spansServers, group.rows.map((item) => item.key)])).toEqual([
      ["project:p1", true, ["a1", "b1"]],
      ["project:p2", false, ["a2"]],
      ["project:other", false, ["b-none"]],
    ])

    const nested = sidebarView(rows, state({ grouping: "server-project" })).groups
    expect(
      nested.map((group) => [group.key, group.open, group.rows, group.children?.map((child) => child.key)]),
    ).toEqual([
      ["server:a", 2, [], ["server:a/project:p1", "server:a/project:p2"]],
      ["server:b", 2, [], ["server:b/project:p1", "server:b/project:other"]],
    ])
    expect(nested[1]?.children?.map((child) => [child.server, child.spansServers])).toEqual([
      ["b", false],
      ["b", false],
    ])
  })

  test("other project group stays last even when it holds the first row", () => {
    const rows = [row({ key: "none", projectID: undefined, order: 0 }), row({ key: "p", projectID: "p9", order: 1 })]
    expect(sidebarView(rows, state({ grouping: "project" })).groups.map((group) => group.key)).toEqual([
      "project:p9",
      "project:other",
    ])
  })

  test("places subagents after their parent in the parent's group and drops orphans", () => {
    const rows = [
      row({ key: "parent", order: 1, projectID: "p1" }),
      row({ key: "other", order: 0, projectID: "p2" }),
      row({ key: "sub-old", open: false, parentKey: "parent", projectID: "p2", updated: 1 }),
      row({ key: "sub-new", open: false, parentKey: "parent", projectID: undefined, updated: 5 }),
      row({ key: "grandchild", open: false, parentKey: "sub-old", updated: 0 }),
      row({ key: "orphan", open: false, parentKey: "missing" }),
      row({ key: "orphan-child", open: false, parentKey: "orphan" }),
    ]

    const groups = sidebarView(rows, state({ grouping: "project" })).groups
    expect(groups.map((group) => [group.key, group.open, group.rows.map((item) => item.key)])).toEqual([
      ["project:p2", 1, ["other"]],
      ["project:p1", 1, ["parent", "sub-new", "sub-old", "grandchild"]],
    ])
  })

  test("keeps an active orphan subagent as a top-level row", () => {
    const rows = [row({ key: "open", order: 0 }), row({ key: "sub", open: false, parentKey: "gone", active: true })]
    expect(keys(rows, state())).toEqual(["open", "sub"])
  })

  const matched = ["match", "active", "recent"]

  test.each<[string, Partial<SidebarViewState>, string[]]>([
    ["status filter", { filters: { status: ["running"], server: [], project: [] } }, matched],
    ["server filter", { filters: { status: [], server: ["b"], project: [] } }, matched],
    ["project filter", { filters: { status: [], server: [], project: ["none"] } }, matched],
    ["hidden recent", { show: { recent: false, subagents: true, serverLabels: false } }, ["match", "miss", "active"]],
  ])("%s drops non-matching rows but keeps the active row", (_, overrides, expected) => {
    const rows = [
      row({ key: "active", open: false, active: true }),
      row({ key: "match", server: "b", projectID: undefined, status: "running" }),
      row({ key: "recent", open: false, server: "b", projectID: undefined, status: "running" }),
      row({ key: "miss", status: "idle" }),
    ]

    expect(keys(rows, state({ ordering: "manual", ...overrides }))).toEqual(expected)
  })

  test("project filter keeps rows of the named project", () => {
    const rows = [row({ key: "p1" }), row({ key: "p2", projectID: "p2" })]
    expect(keys(rows, state({ filters: { status: [], server: [], project: ["p2"] } }))).toEqual(["p2"])
  })

  test("hides an inactive open subagent when its parent is archived", () => {
    const parent = row({ key: "parent", order: 1 })
    const subagent = row({ key: "sub", parentKey: "parent", order: 0 })

    expect(keys([parent, subagent], state())).toEqual(["parent", "sub"])
    expect(keys([{ ...parent, archived: true }, subagent], state())).toEqual([])
    expect(keys([subagent], state())).toEqual([])
  })

  test("hides subagent rows unless shown", () => {
    const rows = [row({ key: "parent" }), row({ key: "sub", open: false, parentKey: "parent" })]

    const hidden = { recent: true, subagents: false, serverLabels: false }
    expect(keys(rows, state({ show: hidden }))).toEqual(["parent"])
    expect(keys(rows, state({ show: { ...hidden, subagents: true } }))).toEqual(["parent", "sub"])
  })

  test("collapsed groups hide their open keys but keep the active row", () => {
    const rows = [
      row({ key: "a1", server: "a", projectID: "p1", order: 0 }),
      row({ key: "a2", server: "a", projectID: "p2", order: 1 }),
      row({ key: "b1", server: "b", projectID: "p1", order: 2 }),
      row({ key: "b2", server: "b", projectID: "p2", order: 3, active: true }),
      row({ key: "c1", server: "c", projectID: "p1", order: 4 }),
    ]

    const view = sidebarView(
      rows,
      state({
        grouping: "server-project",
        collapsed: { "server:a/project:p2": true, "server:b": true, "server:c": true },
      }),
    )

    expect(view.groups.map((group) => [group.key, group.collapsed, group.children?.length])).toEqual([
      ["server:a", false, 2],
      ["server:b", true, 2],
      ["server:c", true, 1],
    ])
    expect(view.groups[0]?.children?.map((child) => child.collapsed)).toEqual([false, true])

    const flat = sidebarView(
      rows,
      state({ grouping: "project", collapsed: { "project:p1": true, "project:p2": true } }),
    )

    expect(flat.groups.map((group) => [group.key, group.collapsed])).toEqual([
      ["project:p1", true],
      ["project:p2", true],
    ])
  })
})
