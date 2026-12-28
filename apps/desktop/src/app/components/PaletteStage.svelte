<script lang="ts">
  import { onMount, type Snippet, tick, untrack } from 'svelte';

  import { paletteRoom, setPaletteRegions } from '../lib/commands';
  import {
    type Box,
    bridgeBetween,
    COMPACT_LIST_WIDTH,
    type Edges,
    type PaneSide,
    type Placement,
    placePreview,
    PREVIEW_MIN_WIDTH,
    type Size,
    STAGE_INSETS,
    widestPreview,
  } from '../lib/previewPlacement';
  import { measureCard, type Sizing } from '../lib/previewSize';
  import { isTauri, subscribe, TAURI_EVENTS } from '../lib/tauri';

  // The compact layout's window: the list as a card on a clear stage, with the
  // preview as a second card beside the row it belongs to. The window covers
  // every place the preview can take, so opening, moving and resizing it is
  // plain layout and never touches the window or the list. The standard layout
  // fills the window and passes through untouched.
  type Props = {
    staged: boolean;
    listHeight: number;
    // Whether a preview is wanted. It shows once it is known where it fits.
    open: boolean;
    // Middle of the row the preview belongs to, from the top of the list.
    // Read whenever the preview is placed.
    rowCenter: () => number;
    // Changes when the preview belongs to another row, or that row moved.
    anchorKey: string;
    // What the preview shows, by identity; `undefined` while its body is on
    // the way. The card is measured once for each, and keeps the size it has
    // until then.
    content: unknown;
    sizing: Sizing;
    // The preview must not be worked with, behind a dialog over the list.
    inert?: boolean;
    // Neither side of the list has room for it.
    onNoRoom: () => void;
    // The window rests in another place, where there may be room.
    onMoved: () => void;
    children: Snippet;
    preview: Snippet;
  };

  const {
    staged,
    listHeight,
    open,
    rowCenter,
    anchorKey,
    content,
    sizing,
    inert = false,
    onNoRoom,
    onMoved,
    children,
    preview,
  }: Props = $props();

  // What the screen leaves around the list. Read when a preview opens and when
  // the window has moved, never in between: nothing else changes it.
  let room = $state<Edges | undefined>(undefined);
  let placement = $state<Placement | undefined>(undefined);

  // Outside the app, or where the window's place is not known, the window
  // itself is the bound; on a screen narrower than that, what a list in its
  // middle leaves, which is where such systems put it.
  const windowRoom = (): Edges => {
    const beside = (window.screen.availWidth - COMPACT_LIST_WIDTH) / 2;
    const side = beside > 0 ? beside : Infinity;
    return {
      left: Math.min(side, STAGE_INSETS.left),
      top: STAGE_INSETS.top,
      right: Math.min(side, window.innerWidth - STAGE_INSETS.left - COMPACT_LIST_WIDTH),
      bottom: window.innerHeight - STAGE_INSETS.top - listHeight,
    };
  };
  let roomRequest = 0;
  const readRoom = async (): Promise<void> => {
    roomRequest += 1;
    const request = roomRequest;
    const answer = isTauri() ? await paletteRoom().catch(() => null) : null;
    // Closed, or asked again, meanwhile.
    if (request !== roomRequest) return;
    room = answer ?? windowRoom();
  };

  const wanted = $derived(staged && open);
  $effect(() => {
    if (!wanted) return;
    untrack(() => void readRoom());
    return () => {
      roomRequest += 1;
      room = undefined;
      placement = undefined;
    };
  });
  let cardEl: HTMLDivElement | undefined = $state();
  // Bumped when something in the card was opened or closed.
  let revision = $state(0);
  const noteChange = async (): Promise<void> => {
    await tick();
    revision += 1;
  };
  // The size the content asked for, before the screen had its say.
  let size: Size | undefined;
  let measuredFor: readonly unknown[] = [];
  $effect(() => {
    if (!wanted) {
      size = undefined;
      measuredFor = [];
      return;
    }
    if (cardEl === undefined || room === undefined || content === undefined) return;
    void anchorKey;
    const card = cardEl;
    const widest = Math.max(PREVIEW_MIN_WIDTH, widestPreview(room));
    const measureFor = [content, sizing, revision, widest];
    if (size === undefined || measureFor.some((part, index) => part !== measuredFor[index])) {
      measuredFor = measureFor;
      size = measureCard(card, sizing, widest, size);
    }
    const side: PaneSide | undefined = untrack(() => placement?.side);
    const request = { rowCenter: rowCenter(), listHeight, room, side };
    let placed = placePreview({ ...request, size });
    if (placed && placed.width < size.width) {
      // Kept on a side with less room than the other: the lines wrap sooner.
      const narrow = measureCard(card, sizing, placed.width, undefined);
      placed = placePreview({ ...request, size: { ...size, height: narrow.height } });
    }
    placement = placed;
    if (placed === undefined) untrack(onNoRoom);
  });

  // A drag moves the window all along; the preview goes with it and is placed
  // again once the window rests.
  const MOVE_SETTLE_MS = 120;
  onMount(() => {
    let settling: number | undefined;
    const off = subscribe(TAURI_EVENTS.paletteMoved, () => {
      window.clearTimeout(settling);
      settling = window.setTimeout(() => {
        if (wanted) void readRoom();
        onMoved();
      }, MOVE_SETTLE_MS);
    });
    return () => {
      window.clearTimeout(settling);
      off();
    };
  });

  // Everything painted, as the backend wants it: clicks anywhere else go to
  // what is behind the window. Hiding the palette makes the backend forget
  // them, so they are sent again whenever it takes the focus.
  const bridge = $derived(placement && bridgeBetween(listHeight, placement));
  const regions = $derived.by(() => {
    if (!staged || listHeight === 0) return [];
    const boxes: (Box | undefined)[] = [
      { left: 0, top: 0, width: COMPACT_LIST_WIDTH, height: listHeight },
      placement,
      bridge,
    ];
    return boxes.flatMap((box) =>
      box === undefined
        ? []
        : [
            {
              x: box.left + STAGE_INSETS.left,
              y: box.top + STAGE_INSETS.top,
              width: box.width,
              height: box.height,
            },
          ],
    );
  });
  const sendRegions = (): void => {
    if (isTauri()) void setPaletteRegions(regions).catch(() => undefined);
  };
  let sentAny = false;
  $effect(() => {
    // A window that was never a stage has nothing to take back.
    if (regions.length === 0 && !sentAny) return;
    sentAny = true;
    sendRegions();
  });
  const onFocus = (): void => {
    if (staged) sendRegions();
  };

  // The toasts are drawn over the list by the app shell, outside this element.
  $effect(() => {
    if (!staged) return;
    const root = document.documentElement;
    const sides = Object.entries(STAGE_INSETS);
    for (const [side, inset] of sides) root.style.setProperty(`--stage-${side}`, `${inset}px`);
    return () => {
      for (const [side] of sides) root.style.removeProperty(`--stage-${side}`);
    };
  });
</script>

<svelte:window onfocus={onFocus} />

<div
  class="stage"
  class:staged
  style:--compact-list-width="{COMPACT_LIST_WIDTH}px"
  data-testid="palette-stage"
>
  {@render children()}
  {#if bridge}
    <!-- The way across the gap: the pointer on it has not left. -->
    <div
      class="bridge"
      style:left="{STAGE_INSETS.left + bridge.left}px"
      style:top="{STAGE_INSETS.top + bridge.top}px"
      style:width="{bridge.width}px"
      style:height="{bridge.height}px"
    ></div>
  {/if}
  {#if wanted}
    <!-- Laid out unseen until its body has landed and it is known where it
         goes, so it never shows at one size and then another. -->
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
    <div
      bind:this={cardEl}
      class="floating-card"
      class:unplaced={placement === undefined}
      data-testid="floating-preview"
      data-side={placement?.side}
      inert={inert || placement === undefined}
      onclick={() => void noteChange()}
      ontogglecapture={() => void noteChange()}
      style:left="{STAGE_INSETS.left + (placement?.left ?? 0)}px"
      style:top="{STAGE_INSETS.top + (placement?.top ?? 0)}px"
      style:width="{placement?.width ?? sizing.maxWidth}px"
      style:height="{placement?.height ?? sizing.maxHeight}px"
      style:--picture-width={sizing.image && `${sizing.image.width}px`}
      style:--picture-ratio={sizing.image && `${sizing.image.width} / ${sizing.image.height}`}
    >
      {@render preview()}
    </div>
  {/if}
</div>

<style>
  .stage {
    position: relative;
    height: 100%;
  }
  /* The list's card. The transform makes it the frame its own dialogs and
     menus are laid out in, so their scrim covers the card and not the clear
     space around it. */
  .stage.staged > :global(.palette) {
    position: absolute;
    top: var(--stage-top);
    bottom: var(--stage-bottom);
    left: var(--stage-left);
    width: var(--compact-list-width);
    height: auto;
    box-shadow: var(--card-shadow);
    transform: translate(0);
  }
  .stage.staged {
    --card-shadow: 0 1px 4px rgba(0, 0, 0, 0.18), 0 6px 20px rgba(0, 0, 0, 0.24);
  }
  .floating-card {
    position: absolute;
    display: flex;
    overflow: hidden;
    box-sizing: border-box;
    border: 1px solid var(--palette-frame-border);
    border-radius: 16px;
    box-shadow: var(--card-shadow);
    transform: translate(0);
  }
  /* The palette remaps the shared colours for its subtree; the preview is
     outside it and has to match. */
  .floating-card {
    --bg: var(--palette-bg);
    --fg: var(--palette-fg);
    --muted: var(--palette-muted);
    --border: var(--palette-divider);
    --bg-selected: var(--palette-selected);
    background: var(--palette-bg);
    color: var(--palette-fg);
  }
  .floating-card.unplaced {
    visibility: hidden;
  }
  .bridge {
    position: absolute;
  }
  .floating-card > :global(.preview-pane),
  .floating-card > :global(.combined-preview) {
    flex: 1;
    min-width: 0;
    padding: 0.7rem 0.9rem;
    border-left: none;
  }
  /* A body too far off to be laid out would measure as empty. */
  .floating-card:global(.measuring .body) {
    content-visibility: visible;
  }
  /* A picture takes its place before it is decoded, so the card does not jump
     when it lands. */
  .floating-card :global(.image-frame .image) {
    width: var(--picture-width, auto);
    aspect-ratio: var(--picture-ratio, auto);
  }
</style>
