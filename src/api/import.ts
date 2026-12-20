import { invoke } from "@tauri-apps/api/core";
import type { ImportCatalog, ImportReport, ImportSource } from "../types";

/**
 * List what one source offers.
 *
 * The list is one static index the Pages workflow publishes under
 * `https://xlbbb-cn.github.io/ai-chat/import/<source>/index.json`
 * (`scripts/gen-import-index.py`), so there is no GitHub API call to wait for.
 */
export async function listImportCatalog(source: ImportSource): Promise<ImportCatalog> {
  return invoke("list_import_catalog", { source });
}

/**
 * Import the checked entries. Both sources overwrite what is already there
 * (the previous file is kept as a `.bak.<n>` copy).
 */
export async function importCatalogItems(
  source: ImportSource,
  items: string[],
): Promise<ImportReport> {
  return invoke("import_catalog_items", { source, items });
}
