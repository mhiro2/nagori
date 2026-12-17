<script lang="ts">
  // The longer explanation of a row, folded behind a "More info" toggle so
  // the row itself stays one line. A native <details>, so it opens from the
  // keyboard and its text stays readable to assistive technology.
  type Props = {
    label: string;
    text: string;
    id?: string | undefined;
  };

  const { label, text, id }: Props = $props();
</script>

<details class="settings-more">
  <summary>{label}</summary>
  <p {id}>{text}</p>
</details>

<style>
  .settings-more {
    color: var(--muted);
    font-size: 0.8571rem;
  }
  summary {
    width: fit-content;
    color: var(--accent);
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::after {
    content: '›';
    display: inline-block;
    margin-left: 0.3rem;
    transition: transform 0.12s ease;
  }
  .settings-more[open] summary::after {
    transform: rotate(90deg);
  }
  summary:focus-visible {
    border-radius: 3px;
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  p {
    margin: 0.3rem 0 0;
    line-height: 1.45;
  }
</style>
