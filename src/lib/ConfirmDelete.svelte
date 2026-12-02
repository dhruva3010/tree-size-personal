<script lang="ts">
  // Asks before anything is deleted. Sending something to the Recycle Bin can
  // be undone there, so that is the plain choice. Deleting for good is the
  // red one, and Cancel is what Enter does until the red button is chosen.

  import Icon from "./Icon.svelte";
  import { bytes, count } from "./format";
  import { BIN } from "./platform";
  import { app, confirmDelete } from "./state.svelte";

  const pending = $derived(app.confirm!);
  const item = $derived(pending.item);

  const contents = $derived.by(() => {
    if (!item.isDir || item.isLink) return "";
    const files = `${count(item.files)} ${item.files === 1 ? "file" : "files"}`;
    const folders = `${count(item.dirs)} ${item.dirs === 1 ? "folder" : "folders"}`;
    return item.dirs > 0 ? `${files} in ${folders}` : files;
  });

  function cancel() {
    app.confirm = null;
  }

  function focusFirst(node: HTMLButtonElement) {
    node.focus();
  }

  function onKeydown(event: KeyboardEvent) {
    event.stopPropagation();
    if (event.key === "Escape") cancel();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onmousedown={cancel}></div>
<div
  class="dialog"
  role="alertdialog"
  aria-modal="true"
  aria-labelledby="confirm-title"
  tabindex="-1"
  onkeydown={onKeydown}
>
  <div class="icon" class:danger={pending.permanent}>
    <Icon name="trash" size={20} />
  </div>
  <div class="body">
    <h2 id="confirm-title">
      {pending.permanent ? "Delete this permanently?" : `Move this to the ${BIN}?`}
    </h2>
    <p class="path" title={item.path}>{item.path}</p>
    <p class="facts num">
      {#if item.isLink}
        A link. Only the link is removed, not what it points to.
      {:else}
        {bytes(item.allocated)} on disk{contents ? `, ${contents}` : ""}
      {/if}
    </p>
    {#if pending.permanent}
      <p class="warning">This cannot be undone. It will not go to the {BIN}.</p>
    {/if}
  </div>
  <div class="buttons">
    {#if pending.permanent}
      <button class="button" use:focusFirst onclick={cancel}>Cancel</button>
      <button class="button danger" onclick={confirmDelete}>Delete permanently</button>
    {:else}
      <button class="button" onclick={cancel}>Cancel</button>
      <button class="button primary" use:focusFirst onclick={confirmDelete}>
        Move to {BIN}
      </button>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 30;
    background: rgba(8, 10, 16, 0.42);
  }

  .dialog {
    position: fixed;
    z-index: 31;
    top: 50%;
    left: 50%;
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 16px;
    width: min(480px, calc(100% - 32px));
    padding: 22px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    box-shadow: var(--shadow);
    transform: translate(-50%, -50%);
  }

  .icon {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent);
  }

  .icon.danger {
    background: var(--danger-soft);
    color: var(--danger);
  }

  .body {
    min-width: 0;
  }

  h2 {
    margin: 0 0 6px;
    font-size: 16px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  p {
    margin: 0;
  }

  .path {
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }

  .facts {
    margin-top: 4px;
    color: var(--muted);
  }

  .warning {
    margin-top: 10px;
    color: var(--danger);
    font-weight: 600;
  }

  .buttons {
    grid-column: 1 / -1;
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 14px;
  }

  .button.danger {
    border-color: transparent;
    background: var(--danger);
    color: #fff;
    font-weight: 600;
  }

  .button.danger:hover {
    filter: brightness(1.08);
  }
</style>
