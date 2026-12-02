<script lang="ts">
  // What a file operation is doing while it runs, and how it went afterwards.
  // Both sit in the same place above the status bar.

  import Icon from "./Icon.svelte";
  import { bytes, count } from "./format";
  import { app, cancelOperation, dismissNotice, type Busy } from "./state.svelte";

  // A clock that only ticks while something runs, for the time taken so far.
  let now = $state(Date.now());
  $effect(() => {
    if (!app.busy) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(timer);
  });

  /** How much is done, from 0 to 1, or null when there is no way to tell. */
  function fraction(busy: Busy): number | null {
    if (!busy.total) return null;
    const done = busy.progress ?? { files: 0, bytes: 0 };
    // A copy is measured in bytes, since one large file can be most of it.
    // A delete is measured in files, since each takes about as long.
    const [part, whole] =
      busy.kind === "copy" && busy.total.bytes > 0
        ? [done.bytes, busy.total.bytes]
        : [done.files, busy.total.files];
    return whole > 0 ? Math.min(1, part / whole) : null;
  }

  function numbers(busy: Busy): string {
    const done = busy.progress;
    if (!done) return busy.detail;
    const files = (n: number) => `${count(n)} ${n === 1 ? "file" : "files"}`;
    if (busy.kind === "delete") {
      const of = busy.total ? ` of ${count(Math.max(busy.total.files, done.files))}` : "";
      return `${count(done.files)}${of} files deleted, ${bytes(done.bytes)} freed`;
    }
    if (busy.kind === "copy" && busy.total && busy.total.bytes > 0) {
      const whole = Math.max(busy.total.bytes, done.bytes);
      return `${bytes(done.bytes)} of ${bytes(whole)}, ${files(done.files)}`;
    }
    return `${files(done.files)}, ${bytes(done.bytes)}`;
  }

  function elapsed(busy: Busy): string {
    const seconds = Math.max(0, Math.floor((now - busy.startedAt) / 1000));
    return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  }
</script>

{#if app.busy}
  {@const busy = app.busy}
  {@const done = fraction(busy)}
  {@const line = numbers(busy)}
  <!-- While something runs, the list underneath is not to be changed. -->
  <div class="shield"></div>
  <div class="card busy" role="status" aria-live="off">
    <div class="text">
      <div class="head">
        <strong>{busy.label}</strong>
        <span class="num time">{elapsed(busy)}</span>
      </div>
      <div
        class="bar"
        class:unknown={done === null}
        role="progressbar"
        aria-label={busy.label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={done === null ? undefined : Math.round(done * 100)}
      >
        <span style:width={done === null ? undefined : `${done * 100}%`}></span>
      </div>
      {#if line}<span class="num">{line}</span>{/if}
    </div>
    {#if busy.cancellable}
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
    width: min(460px, calc(100% - 32px));
    padding: 12px 12px 12px 16px;
    animation: appear 0.15s 0.3s both;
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

  .busy .text {
    flex: 1;
    gap: 7px;
    padding: 0;
  }

  .head {
    display: flex;
    align-items: baseline;
    gap: 12px;
  }

  .head strong {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .text strong {
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .text > span,
  .time {
    color: var(--muted);
    font-size: 12px;
  }

  .bar {
    position: relative;
    height: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
    transition: width 0.15s linear;
  }

  /* No way to tell how far along it is: a piece that keeps moving. */
  .bar.unknown span {
    position: absolute;
    width: 32%;
    animation: slide 1.3s ease-in-out infinite;
  }

  @keyframes slide {
    from {
      left: -32%;
    }
    to {
      left: 100%;
    }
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
</style>
