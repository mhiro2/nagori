<script lang="ts">
  import { markSpans, matchRanges } from '../lib/highlightQuery';
  import HighlightedText from './HighlightedText.svelte';
  import { tokenize, type Span } from './tokenize';

  type MarkedSpan = Span & { matchIndex?: number };

  type Props = {
    text: string;
    language: string | null;
    // Drives the syntax highlight + line-number gutter rendering. Non-code
    // bodies (text / richText / unknown) collapse to a `<pre>` carrying only
    // the query-match highlight.
    isCode: boolean;
    // The query the preview belongs to (searchState.appliedQuery), so the
    // body marks the same hits the result row does. Code bodies overlay the
    // marks on their grammar colouring rather than replacing it. The match
    // scan caps itself, so a large body stays bounded.
    query?: string | undefined;
    // Ordinal of the match the pane has stepped to (see PreviewPane).
    currentMatch?: number | undefined;
  };

  let { text, language, isCode, query, currentMatch }: Props = $props();

  const tokens = $derived<MarkedSpan[]>(
    isCode ? markSpans(tokenize(text, language), matchRanges(text, query)) : [],
  );
  // Line numbers only make sense for the multi-line code body. The url body
  // shares the highlighter for inline URL colouring but stays single-line.
  const showLineNumbers = $derived(isCode && tokens.length > 0);
  const tokenLines = $derived<MarkedSpan[][]>(showLineNumbers ? splitTokensByLine(tokens) : []);

  // Walk the token stream and break each token at every `\n`. Newlines become
  // line boundaries (dropped from the rendered span text — the `display:block`
  // on `.line` paints the break). Tokens that span multiple lines (block
  // comments, multi-line strings) emit one span per line with the same kind
  // so colouring is preserved across the gutter.
  function splitTokensByLine(allTokens: MarkedSpan[]): MarkedSpan[][] {
    const lines: MarkedSpan[][] = [[]];
    for (const tok of allTokens) {
      const parts = tok.text.split('\n');
      for (let idx = 0; idx < parts.length; idx += 1) {
        if (idx > 0) lines.push([]);
        const part = parts[idx];
        if (part && part.length > 0) {
          lines[lines.length - 1]!.push({ ...tok, text: part });
        }
      }
    }
    return lines;
  }
</script>

<!-- A matched piece of a token renders as a <mark> carrying the token's
     grammar class, so the colour survives under the match wash. -->
{#snippet token(tok: MarkedSpan)}
  {#if tok.matchIndex !== undefined}
    <mark
      class="match {tok.kind}"
      class:current={tok.matchIndex === currentMatch}
      data-match={tok.matchIndex}
    >
      {tok.text}
    </mark>
  {:else}
    <span class={tok.kind}>{tok.text}</span>
  {/if}
{/snippet}

{#if showLineNumbers}
  <pre class="body code with-lines"><code
      >{#each tokenLines as line, lineIdx (lineIdx)}<span class="line"
          ><span class="lineno" aria-hidden="true"
          ></span>{#each line as tok, idx (idx)}{@render token(tok)}{/each}</span
        >{/each}</code
    ></pre>
{:else if isCode}
  <pre class="body code"><code
      >{#each tokens as tok, idx (idx)}{@render token(tok)}{/each}</code
    ></pre>
{:else}
  <pre class="body prose"><HighlightedText {text} {query} {currentMatch} /></pre>
{/if}

<style>
  .body {
    /* Text the user may select shows the text cursor over its whole box. */
    cursor: text;
    user-select: text;
    -webkit-user-select: text;
    margin: 0;
    padding: 0.5rem;
    color: var(--fg, #f5f5f5);
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.8125rem;
    white-space: pre-wrap;
    word-break: break-word;
    /* Skip layout/paint for offscreen lines so very long previews don't
       block scroll. `contain-intrinsic-size` gives the browser a placeholder
       height before the offscreen subtree is rendered. */
    content-visibility: auto;
    contain-intrinsic-size: auto 1rem;
  }
  /* Non-code bodies (prose, notes, messages) read in the UI font rather than
     monospace, slightly larger and with more leading for long Japanese / CJK
     text. `pre-wrap` still keeps the copied line breaks and spacing. */
  .body.prose {
    font-family: inherit;
    font-size: 0.875rem;
    line-height: 1.6;
  }
  .body.code code {
    font: inherit;
  }
  /* Same wash as HighlightedText's marks. `:where` keeps this at the
     specificity of the grammar rules below, which come later and so win:
     keywords / strings keep their colour inside a match, and plain text
     inherits instead of taking the UA's black `mark` colour. */
  .body.code :where(mark.match) {
    padding: 0 0.05em;
    border-radius: 2px;
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 32%, transparent);
    color: inherit;
  }
  .body.code :where(mark.match.current) {
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 60%, transparent);
    outline: 1px solid var(--accent, #6c8dff);
  }
  .body :global(.kw) {
    color: var(--syntax-kw, #c08bff);
  }
  .body :global(.str) {
    color: var(--syntax-str, #f0a07b);
  }
  .body :global(.num) {
    color: var(--syntax-num, #f7c97a);
  }
  .body :global(.punct) {
    color: var(--syntax-punct, rgba(255, 255, 255, 0.55));
  }
  .body :global(.comment) {
    color: var(--syntax-comment, rgba(170, 170, 170, 0.7));
    font-style: italic;
  }
  .body :global(.link) {
    color: var(--syntax-link, #7ec8ff);
    text-decoration: underline;
    text-decoration-thickness: 1px;
    text-underline-offset: 2px;
  }
  /* Line-number gutter: CSS counter on each `.line` block; the `.lineno`
     element is aria-hidden so screen readers read the code only. */
  .body.code.with-lines code {
    counter-reset: line;
  }
  .body.code.with-lines :global(.line) {
    counter-increment: line;
    display: block;
  }
  .body.code.with-lines :global(.line .lineno)::before {
    content: counter(line);
    display: inline-block;
    width: 2.5em;
    margin-right: 0.75em;
    padding-right: 0.25em;
    color: var(--muted, rgba(255, 255, 255, 0.35));
    text-align: right;
    user-select: none;
    -webkit-user-select: none;
    border-right: 1px solid var(--border, rgba(255, 255, 255, 0.08));
  }
</style>
