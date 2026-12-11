import { expect, test } from "@playwright/test"
import { sessionHref } from "../utils/app"
import { mockWorkspace } from "../utils/workspace"
import { expectSessionTitle } from "../utils/waits"

const parent = { id: "ses_sub_parent", title: "Parent session" }

const child = { id: "ses_sub_child", title: "Child session", parentID: parent.id }

test("the customized sidebar highlights the subagent a session tab shows, and its tab leads back", async ({ page }) => {
  await mockWorkspace(page, {
    name: "SidebarSubagent",
    sessions: [parent, child],
    seed: {
      tabs: [parent.id],
      settings: { appearance: { tabLayout: "vertical" }, general: { sidebarOrganize: "customize" } },
    },
  })
  await page.goto(sessionHref(parent.id))
  await expectSessionTitle(page, parent.title)
  const sidebar = page.locator('[data-slot="vertical-tabs-sidebar"]')
  const row = sidebar.locator("[data-sidebar-session-row] button[title]").filter({ hasText: child.title })
  await sidebar.getByRole("button", { name: "View options", exact: true }).click()
  await page.getByRole("menuitem", { name: "Show", exact: true }).click()
  await page.getByRole("menuitemcheckbox", { name: /subagents/i }).click()
  await page.keyboard.press("Escape")
  await page.keyboard.press("Escape")

  // Loads the subagent, which routes it through its parent's tab as opening it from the transcript does.
  await page.goto(sessionHref(child.id))
  await expect(row).toHaveAttribute("aria-current", "page")
  await expect(sidebar.locator('[aria-current="page"]')).toHaveCount(1)

  await sidebar.getByRole("link", { name: parent.title, exact: true }).click()
  await expectSessionTitle(page, parent.title)
  await row.click()
  await expect(row).toHaveAttribute("aria-current", "page")
  await expect(sidebar.locator('[aria-current="page"]')).toHaveCount(1)

  await sidebar.getByRole("link", { name: parent.title, exact: true }).click()
  await expectSessionTitle(page, parent.title)
  await expect(sidebar.getByRole("link", { name: parent.title, exact: true })).toHaveAttribute("aria-current", "page")
  await expect(row).not.toHaveAttribute("aria-current", "page")
})
