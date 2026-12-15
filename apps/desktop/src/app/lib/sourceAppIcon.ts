import type { SearchResultDto } from './types';

// Whether to ask for the icon of the app an entry came from. Only the macOS
// shell renders app icons; elsewhere every request would answer 404, so the
// row keeps its kind glyph without asking. A Blocked entry shows nothing of
// itself, and an entry with no recorded source has no app to look up.
export const offersSourceAppIcon = (
  item: Pick<SearchResultDto, 'sensitivity' | 'sourceAppName'>,
  platform: string | undefined,
): boolean =>
  platform === 'macos' && item.sensitivity !== 'Blocked' && item.sourceAppName !== undefined;
