<script lang="ts">
  import Icon from "./Icon.svelte";
  import { bytes, count, duration } from "./format";
  import { app, collapseAll, scan } from "./state.svelte";

  const s = $derived(app.summary!);
</script>

<section class="summary">
  <div class="where">
    <span class="caption">
      {s.cancelled ? "Stopped early, totals are incomplete" : "Scanned"}
    </span>
    <span class="root" title={s.root}>{s.root}</span>
  </div>
  <dl class="num">
    <div>
      <dt>On disk</dt>
      <dd>{bytes(s.allocated)}</dd>
    </div>
    <div>
      <dt>Size</dt>
      <dd>{bytes(s.size)}</dd>
    </div>
    <div>
      <dt>Files</dt>
      <dd>{count(s.files)}</dd>
    </div>
    <div>
      <dt>Folders</dt>
      <dd>{count(s.dirs)}</dd>
    </div>
    <div>
      <dt>Scan time</dt>
      <dd>{duration(s.elapsedMs)}</dd>
    </div>
  </dl>
  <div class="actions">
    <button class="button quiet" onclick={collapseAll} title="Collapse all folders">
      <Icon name="collapse" />
      Collapse all
    </button>
    <button class="button" onclick={() => scan(s.root)} title="Scan this folder again">
      <Icon name="refresh" />
      Rescan
    </button>
  </div>
</section>

<style>
  .summary {
    display: flex;
    align-items: center;
    gap: 28px;
    padding: 14px 16px;
    flex: none;
  }

  .where {
    display: flex;
    flex-direction: column;
    min-width: 120px;
    flex: 1;
  }

  .caption,
  dt {
    color: var(--muted);
    font-size: 11.5px;
  }

  .root {
    overflow: hidden;
    font-size: 18px;
    font-weight: 650;
    letter-spacing: -0.015em;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  dl {
    display: flex;
    gap: 28px;
    margin: 0;
  }

  dd {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    white-space: nowrap;
  }

  .actions {
    display: flex;
    gap: 6px;
  }

  @media (max-width: 980px) {
    dl div:nth-child(n + 4) {
      display: none;
    }
  }
</style>
