<script lang="ts">
  import { onMount, type Snippet, untrack } from 'svelte';

  import { paletteRoom, setPaletteRegions } from '../lib/commands';
  import {
    type Box,
    bridgeBetween,
    COMPACT_LIST_WIDTH,
    type Edges,
    type PaneSide,
    type Placement,
    placePreview,
    type Size,
    STAGE_INSETS,
  } from '../lib/previewPlacement';
  import { isTauri, subscribe, TAURI_EVENTS } from '../lib/tauri';

  // The compact layout's window: the list as a card on a clear stage, with the
  // preview as a second card beside the row it belongs to. The window covers
  // every place the preview can take, so opening, moving and resizing it is
  // plain layout and never touches the window or the list. The other layouts
  // fill the window and pass through untouched.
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
    size: Size;
    // The preview must not be worked with, behind a dialog over the list.
    inert?: boolean;
    // Neither side of the list has room for it.
    onNoRoom: () => void;
    children: Snippet;
    preview: Snippet;
  };

  const {
    staged,
    listHeight,
    open,
    rowCenter,
    anchorKey,
    size,
    inert = false,
    onNoRoom,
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
  $effect(() => {
    if (!wanted || room === undefined) return;
    void anchorKey;
    const side: PaneSide | undefined = untrack(() => placement?.side);
    const placed = placePreview({ size, rowCenter: rowCenter(), listHeight, room, side });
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
  const regions = $derived.by(() => {
    if (!staged || listHeight === 0) return [];
    const boxes: (Box | undefined)[] = [
      { left: 0, top: 0, width: COMPACT_LIST_WIDTH, height: listHeight },
      placement,
      placement && bridgeBetween(listHeight, placement),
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
  {#if wanted && placement}
    <div
      class="floating-card"
      data-testid="floating-preview"
      data-side={placement.side}
      {inert}
      style:left="{STAGE_INSETS.left + placement.left}px"
      style:top="{STAGE_INSETS.top + placement.top}px"
      style:width="{placement.width}px"
      style:height="{placement.height}px"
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
  .floating-card > :global(.preview-pane),
  .floating-card > :global(.combined-preview) {
    flex: 1;
    min-width: 0;
    border-left: none;
  }
</style>
