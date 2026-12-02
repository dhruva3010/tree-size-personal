<script lang="ts">
  // What a file operation is doing while it runs, and how it went afterwards.
  // Both sit in the same place above the status bar.

  import Icon from "./Icon.svelte";
  import { bytes, count } from "./format";
  import { app, cancelOperation, dismissNotice } from "./state.svelte";
</script>

{#if app.busy}
  <!-- While something runs, the list underneath is not to be changed. -->
  <div class="shield"></div>
  <div class="card busy" role="status">
    <span class="spinner"></span>
    <div class="text">
      <strong>{app.busy.label}</strong>
      {#if app.busy.progress}
        <span class="num">
          {count(app.busy.progress.files)}
          {app.busy.progress.files === 1 ? "file" : "files"}, {bytes(app.busy.progress.bytes)}
        </span>
      {/if}
    </div>
    {#if app.busy.cancellable}
      <button class="button quiet" onclick={cancelOperation}>
        <Icon name="stop" size={12} />
        Stop
      </button>
    {/if}
  </div>
{:else if app.notice}
  {@const notice = app.notice}
  <div class="card" class:warn={notice.tone === "warn"} role={notice.tone === "warn" ? "alert" : "status"}>
    <span class="mark"><Icon name={notice.tone === "warn" ? "warning" : "check"} /></span>
    <div class="text">
      <strong>{notice.text}</strong>
      {#if notice.problems.length > 0}
        <ul>
          {#each notice.problems as problem}
            <li><span class="path">{problem.path}</span><span>{problem.reason}</span></li>
          {/each}
          {#if notice.more > 0}
            <li><span>and {count(notice.more)} more</span></li>
          {/if}
        </ul>
      {/if}
    </div>
    <button class="button quiet close" aria-label="Dismiss" onclick={dismissNotice}>
      <Icon name="close" size={14} />
    </button>
  </div>
{/if}

<style>
  .shield {
    position: absolute;
    inset: 56px 0 0;
    z-index: 9;
  }

  .card {
    position: absolute;
    z-index: 10;
    left: 50%;
    bottom: 44px;
    display: flex;
    align-items: flex-start;
    gap: 12px;
    width: max-content;
    max-width: min(680px, calc(100% - 32px));
    padding: 10px 10px 10px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: var(--shadow);
    transform: translateX(-50%);
  }

  /* A quick operation is over before this would even be read. */
  .busy {
    align-items: center;
    animation: appear 0.15s 0.35s both;
  }

  @keyframes appear {
    from {
      opacity: 0;
    }
  }

  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    padding: 4px 0;
    user-select: text;
    -webkit-user-select: text;
  }

  .text strong {
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .text > span {
    color: var(--muted);
    font-size: 12px;
  }

  .mark {
    display: inline-flex;
    padding-top: 5px;
    color: var(--accent);
  }

  .warn .mark {
    color: var(--warn);
  }

  .close {
    width: 28px;
    height: 28px;
    padding: 0;
    justify-content: center;
    flex: none;
  }

  ul {
    max-height: 180px;
    margin: 6px 0 0;
    padding: 0;
    overflow: auto;
    list-style: none;
    font-size: 12px;
  }

  li {
    display: flex;
    flex-direction: column;
    padding: 3px 0;
    color: var(--muted);
  }

  li .path {
    color: var(--text);
    overflow-wrap: anywhere;
  }

  .spinner {
    width: 16px;
    height: 16px;
    border: 2px solid var(--track);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
    flex: none;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
