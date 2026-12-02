<script lang="ts" module>
  import type { ComponentProps } from "svelte";
  import type Icon from "./Icon.svelte";

  export type MenuItem =
    | "separator"
    | {
        label: string;
        icon: ComponentProps<typeof Icon>["name"];
        /** The keyboard shortcut, shown at the right. */
        keys?: string;
        danger?: boolean;
        disabled?: boolean;
        action: () => void;
      };
</script>

<script lang="ts">
  // The menu that opens on a right click. It places itself so that it stays
  // inside the window, and can be used with the arrow keys.

  import IconView from "./Icon.svelte";

  let { x, y, items, onclose }: { x: number; y: number; items: MenuItem[]; onclose: () => void } =
    $props();

  let menu = $state<HTMLDivElement>();
  let left = $state(0);
  let top = $state(0);
  let active = $state(-1);

  const usable = $derived(
    items.flatMap((item, i) => (item !== "separator" && !item.disabled ? [i] : [])),
  );

  $effect(() => {
    if (!menu) return;
    const { width, height } = menu.getBoundingClientRect();
    left = Math.max(4, Math.min(x, window.innerWidth - width - 4));
    top = Math.max(4, y + height > window.innerHeight - 4 ? y - height : y);
    menu.focus();
  });

  function choose(index: number) {
    const item = items[index];
    if (item === "separator" || item.disabled) return;
    onclose();
    item.action();
  }

  function step(by: number) {
    if (usable.length === 0) return;
    const at = usable.indexOf(active);
    active = usable[(at + by + usable.length) % usable.length] ?? usable[0];
    if (at < 0) active = by > 0 ? usable[0] : usable[usable.length - 1];
  }

  function onKeydown(event: KeyboardEvent) {
    event.stopPropagation();
    switch (event.key) {
      case "ArrowDown":
        step(1);
        break;
      case "ArrowUp":
        step(-1);
        break;
      case "Enter":
      case " ":
        if (active >= 0) choose(active);
        break;
      case "Escape":
      case "Tab":
        onclose();
        break;
      default:
        return;
    }
    event.preventDefault();
  }
</script>

<svelte:window onresize={onclose} onblur={onclose} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="backdrop"
  onmousedown={onclose}
  oncontextmenu={(event) => {
    event.preventDefault();
    onclose();
  }}
  onwheel={onclose}
></div>
<div
  class="menu"
  role="menu"
  tabindex="-1"
  bind:this={menu}
  style:left="{left}px"
  style:top="{top}px"
  onkeydown={onKeydown}
  oncontextmenu={(event) => event.preventDefault()}
>
  {#each items as item, i}
    {#if item === "separator"}
      <div class="separator" role="separator"></div>
    {:else}
      <button
        class="item"
        class:danger={item.danger}
        class:active={active === i}
        role="menuitem"
        tabindex="-1"
        disabled={item.disabled}
        onmouseenter={() => (active = item.disabled ? -1 : i)}
        onclick={() => choose(i)}
      >
        <IconView name={item.icon} size={15} />
        <span class="label">{item.label}</span>
        {#if item.keys}<span class="keys">{item.keys}</span>{/if}
      </button>
    {/if}
  {/each}
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 20;
  }

  .menu {
    position: fixed;
    z-index: 21;
    min-width: 232px;
    max-width: 380px;
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: var(--shadow);
    outline: none;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: 6px;
    background: none;
    text-align: left;
  }

  .item.active {
    background: var(--hover);
  }

  .item:disabled {
    color: var(--muted);
    opacity: 0.55;
  }

  .item.danger:not(:disabled) {
    color: var(--danger);
  }

  .item.danger.active {
    background: var(--danger-soft);
  }

  .label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .keys {
    color: var(--muted);
    font-size: 12px;
  }

  .separator {
    height: 1px;
    margin: 5px 4px;
    background: var(--border);
  }
</style>
