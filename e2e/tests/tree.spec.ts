import { test, expect, Page } from '@playwright/test';

// Tree data (hierarchical rows). The harness' "Data source: Tree (3 levels)"
// option mounts `build_tree_model` (e2e/leptos-harness/src/lib.rs): 5 sites
// → 3 warehouses each → 4 items each (80 rows), collapsed by default. The
// `tree-state` span mirrors `GridCanvas::visible_row_count()` after every
// tree command (`on_row_expansion_changed`).
//
// Geometry (default light theme, toggles off under Playwright):
//   header 48px, rows 42px, row-number gutter 42px (80 rows → 2 digits),
//   cell_padding 12px, tree_indent 16px. The chevron slot of a depth-d row
//   spans x = GUTTER + 12 + 16·d … +16 in the first ("Name") column.
const HEADER = 48;
const ROW_H = 42;
const GUTTER = 42;
const PADDING = 12;
const INDENT = 16;

const rowY = (row: number) => HEADER + ROW_H * row + ROW_H / 2;
const chevronX = (depth: number) => GUTTER + PADDING + INDENT * depth + INDENT / 2;
const TEXT_X = 180; // inside the Name column, clear of any chevron

const waitForPaint = (page: Page, ms = 300) => page.waitForTimeout(ms);

const treeState = (page: Page) => page.locator('[data-testid="tree-state"]');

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
