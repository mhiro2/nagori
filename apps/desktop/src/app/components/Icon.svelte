<script module lang="ts">
  // Line icons drawn on a 24-unit grid with `currentColor` strokes, so they
  // follow the text colour of whatever holds them in either theme. Kept as
  // inline SVG rather than font glyphs, which render at different sizes and
  // weights across platform fonts.
  export type IconName =
    | 'search'
    | 'sliders'
    | 'settings'
    | 'close'
    | 'text'
    | 'link'
    | 'code'
    | 'image'
    | 'file'
    | 'files'
    | 'pin'
    | 'keep-open'
    | 'check'
    | 'copy'
    | 'expand'
    | 'collapse'
    | 'info'
    | 'back'
    | 'chevron'
    | 'swap'
    | 'edit'
    | 'tag'
    | 'form'
    | 'scan'
    | 'summary'
    | 'braces'
    | 'tasks'
    | 'shield'
    | 'sparkle'
    | 'appearance'
    | 'command'
    | 'terminal'
    | 'accessibility'
    | 'warning'
    | 'external'
    | 'layers'
    | 'rich-text'
    | 'clipboard'
    | 'trash'
    | 'check-circle';

  // Glyph for an entry's content kind, used where the entry has no picture of
  // its own to show (a result row's leading column, the paste picker's target).
  const KIND_ICON: Record<string, IconName> = {
    text: 'text',
    url: 'link',
    code: 'code',
    image: 'image',
    fileList: 'file',
    richText: 'text',
    unknown: 'text',
  };

  export const kindIcon = (kind: string): IconName => KIND_ICON[kind] ?? 'text';
</script>

<script lang="ts">
  type Props = {
    name: IconName;
    // Rendered edge length in CSS px.
    size?: number;
  };

  const { name, size = 16 }: Props = $props();
</script>

<svg
  class="icon"
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.8"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  {#if name === 'search'}
    <circle cx="10.5" cy="10.5" r="6.5" />
    <path d="M15.5 15.5 20 20" />
  {:else if name === 'sliders'}
    <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
    <circle cx="15" cy="7" r="2" />
    <circle cx="9" cy="17" r="2" />
  {:else if name === 'settings'}
    <circle cx="12" cy="12" r="3" />
    <path
      d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z"
    />
  {:else if name === 'close'}
    <path d="M7 7l10 10M17 7 7 17" />
  {:else if name === 'text'}
    <path d="M5 6h14M5 10h14M5 14h10M5 18h7" />
  {:else if name === 'link'}
    <path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1" />
    <path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1" />
  {:else if name === 'code'}
    <path d="m9 7-5 5 5 5M15 7l5 5-5 5" />
  {:else if name === 'image'}
    <rect x="4" y="5" width="16" height="14" rx="2" />
    <circle cx="9" cy="10" r="1.5" />
    <path d="m20 16-4.5-4.5L7 19" />
  {:else if name === 'file'}
    <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z" />
    <path d="M14 3v5h5" />
  {:else if name === 'files'}
    <path d="M15 7H8a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h7a2 2 0 0 0 2-2V9z" />
    <path d="M9 7V5a2 2 0 0 1 2-2h5l4 4v9a2 2 0 0 1-2 2h-1" />
  {:else if name === 'pin'}
    <path d="M9 4h6l-1 6 3 3H7l3-3z" />
    <path d="M12 13v7" />
  {:else if name === 'keep-open'}
    <rect x="3.5" y="5" width="17" height="14" rx="2.5" />
    <path d="M3.5 9h17" />
    <circle cx="12" cy="13" r="1.8" />
    <path d="M12 14.8V17" />
  {:else if name === 'check'}
    <path d="m5 12.5 4.5 4.5L19 7.5" />
  {:else if name === 'copy'}
    <rect x="9" y="9" width="11" height="11" rx="2" />
    <path d="M15 9V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h3" />
  {:else if name === 'expand'}
    <path d="M14 4h6v6M10 20H4v-6M20 4l-6.5 6.5M4 20l6.5-6.5" />
  {:else if name === 'collapse'}
    <path d="M20 10h-6V4M4 14h6v6M14 10l6.5-6.5M10 14l-6.5 6.5" />
  {:else if name === 'info'}
    <circle cx="12" cy="12" r="8.5" />
    <path d="M12 11v5M12 8h.01" />
  {:else if name === 'back'}
    <path d="M19 12H5M11 6l-6 6 6 6" />
  {:else if name === 'chevron'}
    <path d="m6 9 6 6 6-6" />
  {:else if name === 'swap'}
    <path d="M8 4v16M8 4 5 7M8 4l3 3M16 20V4M16 20l-3-3M16 20l3-3" />
  {:else if name === 'edit'}
    <path d="M4 20h4L19 9l-4-4L4 16z" />
    <path d="m13.5 6.5 4 4" />
  {:else if name === 'tag'}
    <path d="M3.5 12.5V4.5a1 1 0 0 1 1-1h8l8 8-9 9z" />
    <circle cx="8" cy="8" r="1.3" />
  {:else if name === 'form'}
    <rect x="4" y="4" width="16" height="16" rx="2" />
    <path d="M8 9h8M8 13h8M8 17h4" />
  {:else if name === 'scan'}
    <path
      d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16"
    />
    <path d="M8 10h8M8 14h5" />
  {:else if name === 'summary'}
    <path d="M5 7h14M5 12h9" />
    <path d="M5 17h5" />
  {:else if name === 'braces'}
    <path
      d="M9 4H8a2 2 0 0 0-2 2v3.5A2.5 2.5 0 0 1 3.5 12 2.5 2.5 0 0 1 6 14.5V18a2 2 0 0 0 2 2h1"
    />
    <path
      d="M15 4h1a2 2 0 0 1 2 2v3.5a2.5 2.5 0 0 0 2.5 2.5 2.5 2.5 0 0 0-2.5 2.5V18a2 2 0 0 1-2 2h-1"
    />
  {:else if name === 'tasks'}
    <path d="m4 7 2 2 3.5-3.5M4 15.5l2 2 3.5-3.5" />
    <path d="M13 8h7M13 16.5h7" />
  {:else if name === 'shield'}
    <path d="M12 3.5 5 6.5v5.5c0 4.2 3 7.6 7 8.5 4-.9 7-4.3 7-8.5V6.5z" />
    <path d="M9 12h6" />
  {:else if name === 'sparkle'}
    <path d="M12 3.5 13.9 9l5.6 1.9-5.6 1.9L12 18.5l-1.9-5.7-5.6-1.9L10.1 9z" />
    <path d="M18.5 16.5v3M17 18h3" />
  {:else if name === 'appearance'}
    <circle cx="12" cy="12" r="8" />
    <path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" stroke="none" />
  {:else if name === 'command'}
    <path
      d="M9 9V6.5A2.5 2.5 0 1 0 6.5 9H9zm0 0h6m-6 0v6m6-6V6.5A2.5 2.5 0 1 1 17.5 9H15zm0 0v6m0 0h2.5a2.5 2.5 0 1 1-2.5 2.5V15zm0 0H9m0 0v2.5A2.5 2.5 0 1 1 6.5 15H9z"
    />
  {:else if name === 'terminal'}
    <path d="m5 7 5 5-5 5" />
    <path d="M12.5 17H19" />
  {:else if name === 'accessibility'}
    <circle cx="12" cy="5" r="1.6" />
    <path d="M5 8.5c2.3.6 4.6.9 7 .9s4.7-.3 7-.9" />
    <path d="M12 9.4v4.1M9 20l3-6.5 3 6.5" />
  {:else if name === 'warning'}
    <path d="M10.3 4.4 3.2 17a2 2 0 0 0 1.7 3h14.2a2 2 0 0 0 1.7-3L13.7 4.4a2 2 0 0 0-3.4 0Z" />
    <path d="M12 9.5v4M12 16.8h.01" />
  {:else if name === 'layers'}
    <path d="m12 4 8 4-8 4-8-4z" />
    <path d="m4 12 8 4 8-4M4 16l8 4 8-4" />
  {:else if name === 'rich-text'}
    <path d="m5.5 16 5-11h1l5 11M7.6 11.5h6.8" />
    <path d="M5 20h14" />
  {:else if name === 'clipboard'}
    <rect x="8.5" y="3.5" width="7" height="4" rx="1" />
    <path d="M15.5 5.5H17a2 2 0 0 1 2 2V19a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V7.5a2 2 0 0 1 2-2h1.5" />
  {:else if name === 'trash'}
    <path d="M4.5 7h15M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2" />
    <path d="M6.5 7l1 12a2 2 0 0 0 2 1.8h5a2 2 0 0 0 2-1.8l1-12M10 11v6M14 11v6" />
  {:else if name === 'check-circle'}
    <circle cx="12" cy="12" r="8.5" />
    <path d="m8.5 12.2 2.4 2.4 4.6-4.9" />
  {:else if name === 'external'}
    <path d="M14 4h6v6M20 4l-8.5 8.5" />
    <path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4" />
  {/if}
</svg>

<style>
  .icon {
    flex: none;
    display: block;
  }
</style>
