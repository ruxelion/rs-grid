import { test, expect, Page } from '@playwright/test';

// Tree data (hierarchical rows). The harness' "Data source: Tree (3 levels)"
// option mounts `build_tree_model` (e2e/leptos-harness/src/lib.rs): 5 sites
// → 3 warehouses each → 4 items each (80 rows), collapsed by default. The
// `tree-state` span mirrors `GridCanvas::visible_row_count()` after every
// tree command (`on_row_expansion_changed`).
//
// Geometry (default light theme, toggles off under Playwright):
//   header 48px, rows 42px, row-number gutter 42px (80 rows → 2 digits),
//   cell_padding 12px, tree_indent 22px, row-drag handle 20px. The Name
//   column starts with the row-drag handle (x = GUTTER + 12 … +16), then
//   the chevron slot of a depth-d row (x = GUTTER + 16 + 12 + 16·d … +16).
const HEADER = 48;
const ROW_H = 42;
const GUTTER = 42;
const PADDING = 12;
const INDENT = 22;
const HANDLE = 20;

const rowY = (row: number) => HEADER + ROW_H * row + ROW_H / 2;
const chevronX = (depth: number) =>
  GUTTER + HANDLE + PADDING + INDENT * depth + INDENT / 2;
const HANDLE_X = GUTTER + PADDING + HANDLE / 2;
const TEXT_X = 180; // inside the Name column, clear of any chevron

const waitForPaint = (page: Page, ms = 300) => page.waitForTimeout(ms);

const treeState = (page: Page) => page.locator('[data-testid="tree-state"]');
const treeRows = (page: Page) => page.locator('[data-testid="tree-rows"]');

async function openTree(page: Page) {
  await page.goto('/');
  await waitForPaint(page);
  await page
    .locator('[data-testid="data-source-select"]')
    .selectOption('tree');
  await waitForPaint(page, 500);
}

test.describe('tree data', () => {
  test.beforeEach(async ({ page }) => {
    await openTree(page);
  });

  test('starts collapsed: only the 5 roots are visible', async ({ page }) => {
    await expect(treeState(page)).toHaveText('5');
  });

  test('clicking a chevron expands then collapses the row', async ({ page }) => {
    const canvas = page.locator('canvas');
    await canvas.click({ position: { x: chevronX(0), y: rowY(0) } });
    await waitForPaint(page);
    // Site 1 + its 3 warehouses.
    await expect(treeState(page)).toHaveText('8');

    // Warehouse 1.1 (depth 1, display row 1) → its 4 items.
    await canvas.click({ position: { x: chevronX(1), y: rowY(1) } });
    await waitForPaint(page);
    await expect(treeState(page)).toHaveText('12');

    await canvas.click({ position: { x: chevronX(0), y: rowY(0) } });
    await waitForPaint(page);
    await expect(treeState(page)).toHaveText('5');
  });

  test('clicking the cell text does not toggle the row', async ({ page }) => {
    await page.locator('canvas').click({ position: { x: TEXT_X, y: rowY(0) } });
    await waitForPaint(page);
    await expect(treeState(page)).toHaveText('5');
  });

  test('dblclick on a chevron does not open the editor', async ({ page }) => {
    await page
      .locator('canvas')
      .dblclick({ position: { x: chevronX(0), y: rowY(0) } });
    await waitForPaint(page, 400);
    await expect(page.locator('input, textarea')).toHaveCount(0);
    // Two toggles: back to collapsed.
    await expect(treeState(page)).toHaveText('5');
  });

  test('keyboard: Arrow Right expands, Arrow Left collapses, Enter toggles', async ({
    page,
  }) => {
    // Select Site 1's Name cell.
    await page.locator('canvas').click({ position: { x: TEXT_X, y: rowY(0) } });
    await waitForPaint(page);

    await page.keyboard.press('ArrowRight');
    await expect(treeState(page)).toHaveText('8');

    await page.keyboard.press('ArrowLeft');
    await expect(treeState(page)).toHaveText('5');

    await page.keyboard.press('Enter');
    await expect(treeState(page)).toHaveText('8');

    // Down to Warehouse 1.1 (a collapsed child): Arrow Left moves to the
    // parent (nothing collapses), then Enter collapses Site 1.
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowLeft');
    await expect(treeState(page)).toHaveText('8');
    await page.keyboard.press('Enter');
    await expect(treeState(page)).toHaveText('5');
  });

  test('Arrow Right off the tree column still moves the selection', async ({
    page,
  }) => {
    const canvas = page.locator('canvas');
    // "Kind" column (Name is 260px wide).
    await canvas.click({ position: { x: GUTTER + 260 + 40, y: rowY(0) } });
    await waitForPaint(page);
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('Enter');
    await waitForPaint(page);
    await expect(treeState(page)).toHaveText('5');
  });
});

// Row drag (move rows) — the tree demo's Name column has a drag handle.
test.describe('row drag', () => {
  test.beforeEach(async ({ page }) => {
    await openTree(page);
  });

  /** Press on row `from`'s handle, move to `toY` (canvas-relative), release. */
  async function dragRow(page: Page, from: number, toY: number) {
    const box = (await page.locator('canvas').boundingBox())!;
    await page.mouse.move(box.x + HANDLE_X, box.y + rowY(from));
    await page.mouse.down();
    // Several steps so mousemove fires along the way.
    await page.mouse.move(box.x + 200, box.y + toY, { steps: 8 });
    await page.mouse.up();
    await waitForPaint(page);
  }

  test('dragging a root below another reorders the roots', async ({ page }) => {
    // Site 1 → lower quarter of Site 3 (display row 2): after Site 3.
    await dragRow(page, 0, HEADER + ROW_H * 2 + ROW_H * 0.9);
    await expect(treeRows(page)).toHaveText(
      'Site 2|Site 3|Site 1|Site 4|Site 5',
    );
    // Ctrl+Z puts it back.
    await page.keyboard.press('Control+z');
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 2|Site 3|Site 4|Site 5',
    );
  });

  test('dropping onto the middle of a row makes it a child', async ({ page }) => {
    // Open Site 1, then drag Site 5 (display row 7) onto the middle of
    // Site 1: it becomes Site 1's first child. (A collapsed row is never a
    // drop-inside target: open it first.)
    await page
      .locator('canvas')
      .click({ position: { x: chevronX(0), y: rowY(0) } });
    await waitForPaint(page);
    await dragRow(page, 7, rowY(0));
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 5|Warehouse 1.1|Warehouse 1.2|Warehouse 1.3|Site 2|Site 3|Site 4',
    );
  });

  test('dropping onto a collapsed group puts the row inside it', async ({
    page,
  }) => {
    // Site 5 (display row 4) onto the middle of collapsed Site 2: the
    // whole Site 2 row is outlined while hovering, and the drop makes
    // Site 5 its first child (Site 2 opens to show it).
    await dragRow(page, 4, rowY(1));
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 2|Site 5|Warehouse 2.1|Warehouse 2.2|Warehouse 2.3|Site 3|Site 4',
    );
    // One undo entry.
    await page.keyboard.press('Control+z');
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 2|Warehouse 2.1|Warehouse 2.2|Warehouse 2.3|Site 3|Site 4|Site 5',
    );
  });

  test('rows only move on release', async ({ page }) => {
    const box = (await page.locator('canvas').boundingBox())!;
    await page.mouse.move(box.x + HANDLE_X, box.y + rowY(0));
    await page.mouse.down();
    await page.mouse.move(box.x + 200, box.y + HEADER + ROW_H * 2.9, {
      steps: 8,
    });
    await waitForPaint(page);
    // Still dragging: the order is untouched.
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 2|Site 3|Site 4|Site 5',
    );
    await page.mouse.up();
    await waitForPaint(page);
    await expect(treeRows(page)).toHaveText(
      'Site 2|Site 3|Site 1|Site 4|Site 5',
    );
  });

  test('Escape cancels a drag', async ({ page }) => {
    const box = (await page.locator('canvas').boundingBox())!;
    await page.mouse.move(box.x + HANDLE_X, box.y + rowY(0));
    await page.mouse.down();
    await page.mouse.move(box.x + 200, box.y + rowY(3), { steps: 6 });
    await page.keyboard.press('Escape');
    await page.mouse.up();
    await waitForPaint(page);
    await expect(treeRows(page)).toHaveText(
      'Site 1|Site 2|Site 3|Site 4|Site 5',
    );
  });

  test('the handle is disabled while a sort is active', async ({ page }) => {
    // Sort by Name (header click), then try a drag.
    const canvas = page.locator('canvas');
    await canvas.click({ position: { x: GUTTER + 100, y: HEADER / 2 } });
    await waitForPaint(page);
    const before = await treeRows(page).textContent();
    await dragRow(page, 0, HEADER + ROW_H * 2 + ROW_H * 0.9);
    await expect(treeRows(page)).toHaveText(before ?? '');
  });
});

// "Group by department" button (harness): rebuilds the grid as a tree with
// one parent row per department and that department's employees as children
// (`example_common::build_grouped_model`).
test.describe('group by department', () => {
  test('groups the employees under department rows', async ({ page }) => {
    await page.goto('/');
    await waitForPaint(page);
    await page.locator('[data-testid="group-by-dept-toggle"]').click();
    await waitForPaint(page, 500);

    // Collapsed: only the department rows (far fewer than 1 000 employees).
    const departments = Number(await treeState(page).textContent());
    expect(departments).toBeGreaterThan(3);
    expect(departments).toBeLessThan(40);

    // Select the first department's Name cell, then Arrow Right expands it.
    await page
      .locator('canvas')
      .click({ position: { x: 200, y: rowY(0) } });
    await page.keyboard.press('ArrowRight');
    await waitForPaint(page);
    const expanded = Number(await treeState(page).textContent());
    expect(expanded).toBeGreaterThan(departments + 5);

    // Turning the grouping off restores the flat grid.
    await page.locator('[data-testid="group-by-dept-toggle"]').click();
    await waitForPaint(page, 500);
    await expect(treeState(page)).toHaveText('');
  });
});
