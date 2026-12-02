<script lang="ts">
  import Icon from "./Icon.svelte";
  import { bytes } from "./format";
  import { app, scan } from "./state.svelte";
  import type { Drive } from "./types";

  let { compact = false }: { compact?: boolean } = $props();

  const icon = (drive: Drive) =>
    drive.kind === "removable" ? "usb" : drive.kind === "network" ? "network" : "drive";
  const letter = (drive: Drive) => drive.path.replace(/\\$/, "");
  const used = (drive: Drive) => (drive.total > 0 ? (drive.total - drive.free) / drive.total : 0);
  const isCurrent = (drive: Drive) => app.target.toLowerCase() === drive.path.toLowerCase();
</script>

<div class="drives" class:compact>
  {#each app.drives as drive (drive.path)}
    <button
      class="drive"
      class:current={isCurrent(drive)}
      class:nearly-full={used(drive) > 0.9}
      disabled={app.phase === "scanning"}
      title={compact && drive.total > 0
        ? `${bytes(drive.free)} free of ${bytes(drive.total)}`
        : `Scan ${letter(drive)}`}
      onclick={() => scan(drive.path)}
    >
      <span class="icon"><Icon name={icon(drive)} size={compact ? 15 : 20} /></span>
      <span class="text">
        <span class="name">
          <strong>{letter(drive)}</strong>
          {#if drive.label}<span class="label">{drive.label}</span>{/if}
        </span>
        {#if drive.total > 0}
          <span class="meter"><span style:width="{used(drive) * 100}%"></span></span>
          {#if !compact}
            <span class="free num">{bytes(drive.free)} free of {bytes(drive.total)}</span>
          {/if}
        {/if}
      </span>
    </button>
  {/each}
</div>

<style>
  .drives {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 12px;
  }

  .drive {
    display: flex;
    align-items: center;
    gap: 14px;
    width: 250px;
    padding: 14px 16px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    text-align: left;
    transition: border-color 0.12s, box-shadow 0.12s, transform 0.12s;
  }

  .drive:hover:not(:disabled) {
    border-color: var(--accent);
    box-shadow: var(--shadow);
    transform: translateY(-1px);
  }

  .drive:disabled {
    opacity: 0.55;
  }

  .icon {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent);
    flex: none;
  }

  .text {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    flex: 1;
  }

  .name {
    display: flex;
    gap: 8px;
    align-items: baseline;
    font-size: 14px;
  }

  .label {
    overflow: hidden;
    color: var(--muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .meter {
    display: block;
    height: 5px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }

  .meter span {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
  }

  .nearly-full .meter span {
    background: var(--danger);
  }

  .free {
    color: var(--muted);
    font-size: 12px;
  }

  /* The slim form used in the top bar once a scan has been started. */
  .compact {
    flex-wrap: nowrap;
    gap: 6px;
    overflow: hidden;
  }

  .compact .drive {
    gap: 8px;
    width: auto;
    height: 34px;
    padding: 0 10px 0 6px;
    border-color: transparent;
    border-radius: 8px;
    background: transparent;
  }

  .compact .drive:hover:not(:disabled) {
    border-color: transparent;
    background: var(--hover);
    box-shadow: none;
    transform: none;
  }

  .compact .drive.current {
    background: var(--accent-soft);
  }

  .compact .icon {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    background: transparent;
  }

  .compact .text {
    gap: 3px;
    min-width: 56px;
    max-width: 150px;
  }

  .compact .name {
    font-size: 12.5px;
    gap: 5px;
  }

  .compact .meter {
    height: 3px;
  }
</style>
