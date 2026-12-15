import type { Messages } from '../lib/i18n/locales/en';
import type { ContentKind } from '../lib/types';
import type { DatePreset } from '../stores/searchFilters.svelte';

type FilterMessages = Messages['palette']['filters'];

// Date presets in the order the filter menu lists them. `none` is the absence
// of a date condition, so it has no row of its own.
export const DATE_PRESETS: readonly Exclude<DatePreset, 'none'>[] = [
  'today',
  'yesterday',
  'last7days',
  'last30days',
];

export const datePresetLabel = (preset: Exclude<DatePreset, 'none'>, f: FilterMessages): string =>
  f[preset];

export const kindLabel = (kind: ContentKind, f: FilterMessages): string => {
  switch (kind) {
    case 'text':
    case 'richText':
    case 'unknown':
      return f.kindText;
    case 'url':
      return f.kindUrl;
    case 'code':
      return f.kindCode;
    case 'image':
      return f.kindImage;
    case 'fileList':
      return f.kindFiles;
    default:
      return kind;
  }
};
