import { invoke } from "@tauri-apps/api/core";
import type { ImportCatalog, ImportReport, ImportSource } from "../types";

/**
 * List what one repository offers.
 *
 * `preferMirror` routes the file bodies through the `gh-proxy.com` mirror
 * first (the Simplified-Chinese interface does); `null` lets the backend use
 * the configured language.
 */
export async function listImportCatalog(
  source: ImportSource,
  preferMirror?: boolean,
): Promise<ImportCatalog> {
  return invoke("list_import_catalog", { source, preferMirror: preferMirror ?? null });
}

/**
 * Import the checked entries. Both sources overwrite what is already there
 * (the previous file is kept as a `.bak.<n>` copy).
 */
export async function importCatalogItems(
  source: ImportSource,
  items: string[],
  preferMirror?: boolean,
): Promise<ImportReport> {
  return invoke("import_catalog_items", {
    source,
    items,
    preferMirror: preferMirror ?? null,
  });
}
