// Stand-in for the Tauri bridge: serves a synthetic history from memory so the
// real palette can be timed without the backend's share of the latency.

import type {
  EntryPreviewDto,
  SearchCursor,
  SearchPage,
  SearchRequest,
  SearchResultDto,
} from '../src/app/lib/types';

type EventHandler = (event: { event: string; id: number; payload: unknown }) => void;

const NOW = Date.now();

const LONG_BODY = 'サーバーの応答が遅延し、再試行の後に復旧した。'.repeat(120);

const row = (index: number, prefix: string): SearchResultDto => {
  const slot = index % 20;
  const base = {
    id: `${prefix}-${index}`,
    score: 1,
    createdAt: new Date(NOW - index * 300_000).toISOString(),
    pinned: false,
    sensitivity: 'Public' as const,
    rankReasons: [],
    representationSummary: [],
    sourceAppName: slot % 2 === 0 ? 'Terminal' : 'Slack',
  };
  if (slot < 10) return { ...base, kind: 'text', preview: `履歴の項目${index} 日本語テキスト` };
  if (slot < 13) {
    return {
      ...base,
      kind: 'code',
      preview: `fn handler_${index}() { println!("{}", ${index}); }`,
      language: 'rust',
    };
  }
  if (slot < 16) return { ...base, kind: 'url', preview: `https://example.com/path/${index}` };
  if (slot < 18)
    return { ...base, kind: 'text', preview: `障害報告${index} ${LONG_BODY.slice(0, 160)}` };
  if (slot === 18) {
    return { ...base, kind: 'text', preview: '[REDACTED]', sensitivity: 'Secret' };
  }
  return { ...base, kind: 'image', preview: '', imageWidth: 1920, imageHeight: 1080 };
};

const previewText = (id: string): string => `本文 ${id}\n${LONG_BODY}`;

const previewOf = (id: string): EntryPreviewDto => {
  const text = previewText(id);
  return {
    id,
    kind: 'text',
    title: null,
    previewText: text,
    body: { type: 'text', text },
    metadata: {
      byteCount: text.length,
      charCount: text.length,
      lineCount: 2,
      truncated: false,
      sensitive: false,
      fullContentAvailable: true,
      language: null,
    },
  } as unknown as EntryPreviewDto;
};

const SETTINGS = {
  locale: 'ja',
  appearance: 'dark',
  captureEnabled: true,
  autoPasteEnabled: true,
  showPreviewPane: true,
  paletteRowCount: 9,
  paletteHotkeys: {},
  confirmClearHistory: true,
  onboarding: { accessibilityExplained: true },
};

const SUPPORTED = { status: 'supported' };
const UNSUPPORTED = { status: 'unsupported' };
const CAPABILITIES = {
  platform: 'macos',
  tier: 'supported',
  captureText: SUPPORTED,
  captureImage: SUPPORTED,
  captureFiles: SUPPORTED,
  writeText: SUPPORTED,
  writeImage: SUPPORTED,
  clipboardMultiRepresentationWrite: SUPPORTED,
  autoPaste: SUPPORTED,
  globalHotkey: SUPPORTED,
  frontmostApp: SUPPORTED,
  permissionsUi: SUPPORTED,
  updateCheck: SUPPORTED,
  previewQuickLook: UNSUPPORTED,
  aiActions: UNSUPPORTED,
  imageTextRecognition: UNSUPPORTED,
};

let callbackId = 0;
const callbacks = new Map<number, EventHandler>();
const listeners = new Map<string, number[]>();

export const calls = { search: 0, preview: 0 };

// The history every search matches in full, handed out in pages.
let rows: SearchResultDto[] = [];
export const setRowCount = (count: number, prefix = 'e'): void => {
  rows = Array.from({ length: count }, (_, index) => row(index, prefix));
};
export const prependRow = (id: string): void => {
  rows = [{ ...row(0, 'new'), id }, ...rows];
};

const search = (request: SearchRequest) => {
  calls.search += 1;
  return {
    results: rows.slice(0, request.limit),
    totalCandidates: rows.length,
    searchElapsedMs: 0,
    summaryElapsedMs: 0,
    totalElapsedMs: 0,
  };
};

let order: SearchResultDto[] = [];
const page = (offset: number, count: number): SearchPage => {
  const end = offset + count;
  return {
    results: order.slice(offset, end),
    next: end < order.length ? { session: 1, offset: end } : null,
    truncated: false,
  };
};

const invoke = (command: string, args: Record<string, unknown>): unknown => {
  switch (command) {
    case 'search_clipboard':
      return search(args['request'] as SearchRequest);
    case 'search_rest': {
      const listed = new Set(args['listed'] as string[]);
      order = rows.filter((candidate) => !listed.has(candidate.id));
      return page(0, args['count'] as number);
    }
    case 'search_next':
      return page((args['cursor'] as SearchCursor).offset, args['count'] as number);
    case 'refresh_search_rows': {
      const ids = new Set(args['ids'] as string[]);
      return rows.filter((candidate) => ids.has(candidate.id));
    }
    case 'get_entry_preview':
      calls.preview += 1;
      return previewOf(args['entryId'] as string);
    case 'get_settings':
      return SETTINGS;
    case 'get_capabilities':
      return CAPABILITIES;
    case 'get_permissions':
      return [{ kind: 'accessibility', state: 'granted' }];
    case 'list_source_apps':
      return ['Terminal', 'Slack'];
    case 'plugin:event|listen': {
      const event = args['event'] as string;
      const handler = args['handler'] as number;
      listeners.set(event, [...(listeners.get(event) ?? []), handler]);
      return handler;
    }
    default:
      return null;
  }
};

export const emit = (event: string, payload: unknown): void => {
  for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
};

export const installBridge = (): void => {
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
      transformCallback: (callback: EventHandler): number => {
        callbackId += 1;
        callbacks.set(callbackId, callback);
        return callbackId;
      },
      unregisterCallback: (id: number): void => {
        callbacks.delete(id);
      },
      convertFileSrc: (path: string): string => path,
      invoke: async (command: string, args?: Record<string, unknown>): Promise<unknown> =>
        invoke(command, args ?? {}),
    },
  });
};
