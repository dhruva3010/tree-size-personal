<script lang="ts">
  import Icon from "./Icon.svelte";
  import { bytes, count, duration } from "./format";
  import { app, cancel } from "./state.svelte";

  const p = $derived(app.progress);
</script>

<section class="scanning" aria-live="polite">
  <div class="card">
    <div class="title">
      <span class="pulse"></span>
      <span>Scanning <strong>{app.target}</strong></span>
    </div>
    <div class="bar"><span></span></div>
    <dl class="num">
      <div>
        <dt>Files</dt>
        <dd>{count(p?.files ?? 0)}</dd>
      </div>
      <div>
        <dt>Folders</dt>
        <dd>{count(p?.dirs ?? 0)}</dd>
      </div>
      <div>
        <dt>On disk</dt>
        <dd>{bytes(p?.allocated ?? 0)}</dd>
      </div>
      <div>
        <dt>Time</dt>
        <dd>{duration(p?.elapsedMs ?? 0)}</dd>
      </div>
    </dl>
    <button class="button" onclick={cancel}>
      <Icon name="stop" />
      Stop and show what was found
    </button>
  </div>
</section>

<style>
  .scanning {
    display: grid;
    place-items: center;
    flex: 1;
    padding: 32px;
  }

  .card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 22px;
    width: min(560px, 100%);
    padding: 32px;
    border: 1px solid var(--border);
    border-radius: 16px;
    background: var(--surface);
    box-shadow: var(--shadow);
  }

  .title {
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: 100%;
    font-size: 16px;
  }

  .title span:last-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pulse {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse 1.2s ease-in-out infinite;
    flex: none;
  }

  .bar {
    width: 100%;
    height: 5px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }

  .bar span {
    display: block;
    width: 35%;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
    animation: slide 1.3s ease-in-out infinite;
  }

  dl {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    width: 100%;
    margin: 0;
  }

  dl div {
    text-align: center;
  }

  dt {
    color: var(--muted);
    font-size: 12px;
  }

  dd {
    margin: 2px 0 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  @keyframes slide {
    0% {
      transform: translateX(-100%);
    }
    100% {
      transform: translateX(290%);
    }
  }

  @keyframes pulse {
    50% {
      opacity: 0.35;
      transform: scale(0.8);
    }
  }
</style>
