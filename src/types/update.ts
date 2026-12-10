/** A bundle attached to a GitHub release. */
export interface UpdateAsset {
  name: string;
  download_url: string;
  size: number;
  kind: string;
  recommended: boolean;
}

/** Result of a GitHub release update check. */
export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  has_update: boolean;
  release_name: string;
  release_notes: string;
  release_url: string;
  published_at?: string;
  prerelease: boolean;
  assets: UpdateAsset[];
  has_platform_asset: boolean;
  platform: string;
}

/** Payload of the `update-download-progress` event. */
export interface UpdateDownloadProgress {
  asset_name: string;
  downloaded: number;
  total: number;
  done: boolean;
}
