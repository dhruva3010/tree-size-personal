<script lang="ts">
  import { onMount } from "svelte";
  import Activity from "./lib/Activity.svelte";
  import ConfirmDelete from "./lib/ConfirmDelete.svelte";
  import DriveList from "./lib/DriveList.svelte";
  import Icon from "./lib/Icon.svelte";
  import ScanProgress from "./lib/ScanProgress.svelte";
  import SummaryBar from "./lib/SummaryBar.svelte";
  import TreeTable from "./lib/TreeTable.svelte";
  import { bytes, count } from "./lib/format";
  import { app, chooseFolder, init, toggleFailures } from "./lib/state.svelte";

  onMount(() => {
    init().catch((error) => (app.error = String(error)));
  });
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
        <rect x="2" y="2" width="11" height="20" rx="3" fill="var(--accent)" />
        <rect x="15" y="2" width="7" height="11" rx="2.5" fill="var(--accent)" opacity="0.6" />
        <rect x="15" y="15" width="7" height="7" rx="2.5" fill="var(--accent)" opacity="0.32" />
      </svg>
      <span>Tree Size Personal</span>
    </div>
    {#if app.phase !== "idle"}
      <DriveList compact />
    {/if}
    <div class="spacer"></div>
    <button
      class="button"
      onclick={chooseFolder}
      disabled={app.phase === "scanning" || app.busy !== null}
    >
      <Icon name="open" />
      Choose folder
    </button>
  </header>

  {#if app.error}
    <div class="error" role="alert">
      <Icon name="warning" />
      <span>{app.error}</span>
      <button class="button quiet" onclick={() => (app.error = "")}>Dismiss</button>
    </div>
  {/if}

  <main>
    {#if app.phase === "scanning"}
      <ScanProgress />
    {:else if app.phase === "ready" && app.summary}
      <SummaryBar />
      <TreeTable />
    {:else}
      <section class="welcome">
        <h1>See where your disk space went</h1>
        <p>Pick a drive to scan, or choose any folder.</p>
        <DriveList />
      </section>
    {/if}
  </main>

  {#if app.phase === "ready" && app.summary}
    {@const s = app.summary}
    <footer class="statusbar num">
      <span>{count(s.files + s.dirs)} items</span>
      <span>{bytes(s.memoryBytes)} of memory in use for this scan</span>
      <div class="spacer"></div>
      {#if s.unreadable > 0}
        <button class="unreadable" onclick={toggleFailures}>
          <Icon name="warning" size={14} />
          {count(s.unreadable)}
          {s.unreadable === 1 ? "folder" : "folders"} could not be read
        </button>
      {/if}
    </footer>
    {#if app.failures}
      <div class="failures">
        <div class="failures-head">
          <strong>Folders that could not be read</strong>
          <span>Their contents are not included in the totals.</span>
          <div class="spacer"></div>
          <button class="button quiet" onclick={toggleFailures}>Close</button>
        </div>
        <ul>
          {#each app.failures as failure}
            <li><span class="path">{failure.path}</span><span class="reason">{failure.reason}</span></li>
          {/each}
        </ul>
      </div>
    {/if}
    <Activity />
    {#if app.confirm}
      <ConfirmDelete />
    {/if}
  {/if}
</div>

<style>
  .shell {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .topbar {
    display: flex;
    align-items: center;
    gap: 16px;
    height: 56px;
    padding: 0 16px;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    flex: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 14px;
    font-weight: 650;
    letter-spacing: -0.01em;
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  main {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }

  .error {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 16px;
    background: var(--danger-soft);
    color: var(--danger);
    user-select: text;
    -webkit-user-select: text;
  }

  .error span {
    flex: 1;
  }

  .welcome {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    flex: 1;
    gap: 6px;
    padding: 32px;
    text-align: center;
  }

  .welcome h1 {
    margin: 0;
    font-size: 26px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  .welcome p {
    margin: 0 0 22px;
    color: var(--muted);
    font-size: 14px;
  }

  .statusbar {
    display: flex;
    align-items: center;
    gap: 18px;
    height: 30px;
    padding: 0 16px;
    border-top: 1px solid var(--border);
    background: var(--surface);
    color: var(--muted);
    font-size: 12px;
    flex: none;
  }

  .unreadable {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 22px;
    padding: 0 8px;
    border: 0;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    font-size: 12px;
  }

  .unreadable:hover {
    filter: brightness(1.08);
  }

  .failures {
    position: absolute;
    right: 16px;
    bottom: 40px;
    width: min(720px, calc(100% - 32px));
    max-height: 45%;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: var(--shadow);
  }

  .failures-head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px 8px 14px;
    border-bottom: 1px solid var(--border);
  }

  .failures-head span {
    color: var(--muted);
  }

  .failures ul {
    margin: 0;
    padding: 6px 0;
    overflow: auto;
    list-style: none;
    user-select: text;
    -webkit-user-select: text;
  }

  .failures li {
    display: flex;
    gap: 16px;
    padding: 4px 14px;
  }

  .failures .path {
    flex: 1;
    overflow-wrap: anywhere;
  }

  .failures .reason {
    color: var(--muted);
    white-space: nowrap;
  }
</style>
