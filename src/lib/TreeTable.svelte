<script lang="ts">
  // The tree, drawn as a list that only ever holds the rows on screen. The
  // Rust side keeps the full list of visible rows; this asks it for the slice
  // in view whenever the list is scrolled, resized or changed.

  import Icon from "./Icon.svelte";
  import { backend } from "./api";
  import { bytes, count, date, percent } from "./format";
  import { app, sortBy, toggle } from "./state.svelte";
  import { Flag, type RowInfo, type SortKey } from "./types";

  const ROW = 30;
  const HEADER = 34;
  /** Rows kept ready above and below the visible ones, for smooth scrolling. */
  const OVERSCAN = 12;

  const columns: { key: SortKey; label: string; numeric: boolean }[] = [
    { key: "name", label: "Name", numeric: false },
    { key: "allocated", label: "On disk", numeric: true },
    { key: "size", label: "Size", numeric: true },
    { key: "files", label: "Files", numeric: true },
    { key: "modified", label: "Modified", numeric: false },
  ];

  let viewport = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let height = $state(0);
  let rows = $state.raw<RowInfo[]>([]);
  let start = $state(0);
  let selectedId = $state<number | null>(null);
  /** A row to select once it has been loaded, after a jump with the keyboard. */
  let pendingIndex = -1;
  let request = 0;

  const first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - OVERSCAN));
  const last = $derived(
    Math.min(app.total, Math.ceil((scrollTop + Math.max(0, height - HEADER)) / ROW) + OVERSCAN),
  );

  $effect(() => {
    void app.version;
    const [from, to] = [first, last];
    const mine = ++request;
    backend.rows(from, to).then((page) => {
      // A newer request is on its way; this answer is out of date.
      if (mine !== request) return;
      rows = page.rows;
      start = page.start;
      if (page.total !== app.total) app.total = page.total;
      if (pendingIndex >= 0) {
        const row = rows[pendingIndex - start];
        if (row) selectedId = row.id;
        pendingIndex = -1;
      }
    });
  });

  function selectedIndex(): number {
    const i = rows.findIndex((r) => r.id === selectedId);
    return i < 0 ? -1 : start + i;
  }

  function select(index: number) {
    if (app.total === 0) return;
    index = Math.max(0, Math.min(app.total - 1, index));
    const row = rows[index - start];
    if (row) selectedId = row.id;
    else pendingIndex = index;

    if (!viewport) return;
    const top = index * ROW;
    const visible = height - HEADER;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (top + ROW > viewport.scrollTop + visible) viewport.scrollTop = top + ROW - visible;
  }

  async function toggleRow(row: RowInfo) {
    if (!row.expandable) return;
    selectedId = row.id;
    await toggle(row.id);
  }

  function onKeydown(event: KeyboardEvent) {
    const index = selectedIndex();
    const row = index < 0 ? undefined : rows[index - start];
    const page = Math.max(1, Math.floor((height - HEADER) / ROW) - 1);
    // With nothing selected, the arrow keys start from the top of what is shown.
    const from = index < 0 ? Math.floor(scrollTop / ROW) - 1 : index;

    switch (event.key) {
      case "ArrowDown":
        select(from + 1);
        break;
      case "ArrowUp":
        select(index < 0 ? from + 1 : index - 1);
        break;
      case "PageDown":
        select(from + page);
        break;
      case "PageUp":
        select(from - page);
        break;
      case "Home":
        select(0);
        break;
      case "End":
        select(app.total - 1);
        break;
      case "ArrowRight":
        if (!row) return;
        if (row.expandable && !row.expanded) toggleRow(row);
        else if (row.expanded) select(index + 1);
        break;
      case "ArrowLeft": {
        if (!row) return;
        if (row.expanded) {
          toggleRow(row);
          break;
        }
        // Step out to the folder this row is in.
        for (let i = index - start - 1; i >= 0; i--) {
          if (rows[i].depth < row.depth) {
            select(start + i);
            break;
          }
        }
        break;
      }
      case "Enter":
      case " ":
        if (row) toggleRow(row);
        break;
      default:
        return;
    }
    event.preventDefault();
  }

  function badges(row: RowInfo): { text: string; title: string; tone?: "warn" }[] {
    const out: { text: string; title: string; tone?: "warn" }[] = [];
    const has = (flag: number) => (row.flags & flag) !== 0;
    if (has(Flag.Error))
      out.push({
        text: "no access",
        title: "This folder could not be read, so its contents are not counted.",
        tone: "warn",
      });
    if (has(Flag.Link))
      out.push({
        text: "link",
        title: "A junction or symbolic link. It is listed but not followed.",
      });
    if (has(Flag.HardLinkDup))
      out.push({
        text: "hard link",
        title: "Another name for a file that is already counted elsewhere.",
      });
    if (has(Flag.Compressed))
      out.push({ text: "compressed", title: "Compressed, so it takes less space on disk." });
    if (has(Flag.Cloud))
      out.push({ text: "cloud", title: "Stored online. Only part of it, or none, is on this disk." });
    return out;
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="viewport"
  role="treegrid"
  aria-rowcount={app.total}
  tabindex="0"
  bind:this={viewport}
  bind:clientHeight={height}
  onscroll={() => (scrollTop = viewport!.scrollTop)}
  onkeydown={onKeydown}
>
  <div class="header grid" role="row">
    {#each columns as column}
      {@const active = app.sortKey === column.key}
      <button
        class="heading"
        class:numeric={column.numeric}
        class:active
        role="columnheader"
        aria-sort={active ? (app.descending ? "descending" : "ascending") : "none"}
        onclick={() => sortBy(column.key)}
      >
        <span>{column.label}</span>
        <span class="arrow" class:up={active && !app.descending}><Icon name="sort" size={12} /></span>
      </button>
      {#if column.key === "size"}
        <div class="heading static" role="columnheader">% of parent</div>
      {/if}
    {/each}
  </div>

  <div class="spacer" style:height="{app.total * ROW}px">
    <div class="window" style:transform="translateY({start * ROW}px)">
      {#each rows as row (row.id)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          class="row grid"
          class:selected={row.id === selectedId}
          class:dim={(row.flags & (Flag.Hidden | Flag.System)) !== 0}
          role="row"
          tabindex="-1"
          aria-level={row.depth + 1}
          aria-selected={row.id === selectedId}
          aria-expanded={row.expandable ? row.expanded : undefined}
          onclick={() => (selectedId = row.id)}
          ondblclick={() => toggleRow(row)}
        >
          <div class="name" role="gridcell" style:padding-left="{row.depth * 18 + 6}px">
            {#if row.expandable}
              <button
                class="twisty"
                class:open={row.expanded}
                tabindex="-1"
                aria-label={row.expanded ? "Collapse" : "Expand"}
                onclick={(event) => {
                  event.stopPropagation();
                  toggleRow(row);
                }}
              >
                <Icon name="chevron" size={12} />
              </button>
            {:else}
              <span class="twisty"></span>
            {/if}
            <span class="kind" class:folder={row.isDir}>
              <Icon name={row.isDir ? "folder" : "file"} size={16} />
            </span>
            <span class="label" title={row.name}>{row.name}</span>
            {#each badges(row) as badge}
              <span class="badge" class:warn={badge.tone === "warn"} title={badge.title}>
                {badge.text}
              </span>
            {/each}
          </div>
          <div class="cell num strong" role="gridcell">{bytes(row.allocated)}</div>
          <div class="cell num" role="gridcell">{bytes(row.size)}</div>
          <div class="share" role="gridcell">
            {#if row.depth > 0}
              <span class="track"><span style:width="{row.percent}%"></span></span>
              <span class="num">{percent(row.percent)}</span>
            {/if}
          </div>
          <div class="cell num" role="gridcell">{row.isDir ? count(row.files) : ""}</div>
          <div class="cell num left" role="gridcell">{date(row.modified)}</div>
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    margin: 0 16px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    overflow-x: hidden;
    overflow-y: auto;
    outline: none;
  }

  .viewport:focus-visible {
    border-color: var(--accent);
  }

  .grid {
    display: grid;
    grid-template-columns: minmax(260px, 1fr) 96px 96px 170px 90px 168px;
    align-items: center;
    column-gap: 12px;
    padding: 0 12px 0 4px;
  }

  .header {
    position: sticky;
    top: 0;
    z-index: 1;
    height: 34px;
    border-bottom: 1px solid var(--border);
    background: var(--surface-2);
  }

  .heading {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    text-align: left;
  }

  .heading:first-child {
    padding-left: 12px;
  }

  .heading.numeric {
    flex-direction: row-reverse;
  }

  .heading:not(.static):hover,
  .heading.active {
    color: var(--text);
  }

  .arrow {
    display: inline-flex;
    opacity: 0;
    transition: transform 0.15s;
  }

  .heading:hover .arrow {
    opacity: 0.45;
  }

  .heading.active .arrow {
    opacity: 1;
    color: var(--accent);
  }

  .arrow.up {
    transform: rotate(180deg);
  }

  .spacer {
    position: relative;
  }

  .window {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    will-change: transform;
  }

  .row {
    height: 30px;
  }

  .row:hover {
    background: var(--hover);
  }

  .row.selected {
    background: var(--selected);
  }

  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  .twisty {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--muted);
    flex: none;
  }

  button.twisty:hover {
    background: var(--hover);
    color: var(--text);
  }

  .twisty :global(svg) {
    transition: transform 0.12s;
  }

  .twisty.open :global(svg) {
    transform: rotate(90deg);
  }

  .kind {
    display: inline-flex;
    color: var(--muted);
    flex: none;
  }

  .kind.folder {
    color: var(--folder);
  }

  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dim .label,
  .dim .kind {
    opacity: 0.62;
  }

  .badge {
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--hover);
    color: var(--muted);
    font-size: 11px;
    white-space: nowrap;
    flex: none;
  }

  .badge.warn {
    background: var(--warn-soft);
    color: var(--warn);
  }

  .cell {
    overflow: hidden;
    color: var(--muted);
    text-align: right;
    white-space: nowrap;
  }

  .cell.strong {
    color: var(--text);
    font-weight: 600;
  }

  .cell.left {
    text-align: left;
  }

  .share {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--muted);
  }

  .share .num {
    width: 54px;
    text-align: right;
    flex: none;
  }

  .track {
    height: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
    flex: 1;
  }

  .track span {
    display: block;
    min-width: 2px;
    height: 100%;
    border-radius: 3px;
    background: linear-gradient(90deg, var(--accent), color-mix(in srgb, var(--accent) 65%, #b06cff));
  }
</style>
