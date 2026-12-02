<script lang="ts">
  type Name =
    | "chevron"
    | "folder"
    | "file"
    | "drive"
    | "usb"
    | "network"
    | "open"
    | "refresh"
    | "collapse"
    | "stop"
    | "warning"
    | "sort";

  let { name, size = 16 }: { name: Name; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 16 16"
  fill="none"
  stroke="currentColor"
  stroke-width="1.4"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  {#if name === "chevron"}
    <path d="M6 3.5 10.5 8 6 12.5" />
  {:else if name === "folder"}
    <path
      d="M1.75 4.25c0-.83.67-1.5 1.5-1.5h2.63c.4 0 .78.16 1.06.44l.87.87h4.94c.83 0 1.5.67 1.5 1.5v6.19c0 .83-.67 1.5-1.5 1.5H3.25c-.83 0-1.5-.67-1.5-1.5v-7.5Z"
      fill="currentColor"
      fill-opacity="0.22"
    />
  {:else if name === "file"}
    <path d="M9.25 1.75H4.5c-.69 0-1.25.56-1.25 1.25v10c0 .69.56 1.25 1.25 1.25h7c.69 0 1.25-.56 1.25-1.25V5.25l-3.5-3.5Z" />
    <path d="M9.25 1.75v3.5h3.5" />
  {:else if name === "drive"}
    <rect x="1.75" y="8.25" width="12.5" height="4.5" rx="1.25" />
    <path d="M2.4 8.4 4.1 3.9c.2-.5.66-.85 1.2-.85h5.4c.54 0 1 .34 1.2.85l1.7 4.5" />
    <path d="M11.4 10.5h.01" />
  {:else if name === "usb"}
    <rect x="4.75" y="6.25" width="6.5" height="8" rx="1.25" />
    <path d="M6 6.25v-4h4v4M7.4 3.9h.01M8.7 3.9h.01" />
  {:else if name === "network"}
    <rect x="5.75" y="1.75" width="4.5" height="3.5" rx="0.75" />
    <rect x="1.75" y="10.75" width="4.5" height="3.5" rx="0.75" />
    <rect x="9.75" y="10.75" width="4.5" height="3.5" rx="0.75" />
    <path d="M8 5.25V8M4 10.75V8h8v2.75" />
  {:else if name === "open"}
    <path d="M1.75 12.25v-8c0-.83.67-1.5 1.5-1.5h2.6c.4 0 .78.16 1.06.44l.87.87h3.97c.83 0 1.5.67 1.5 1.5v.7" />
    <path d="M1.9 12.6 3.5 7.9c.14-.4.52-.67.95-.67h9.1c.68 0 1.16.67.95 1.32l-1.27 3.8c-.14.4-.52.68-.95.68H2.85" />
  {:else if name === "refresh"}
    <path d="M13.25 8a5.25 5.25 0 1 1-1.54-3.71" />
    <path d="M13.25 2.5v2.75H10.5" />
  {:else if name === "collapse"}
    <path d="M4 6.5 8 3l4 3.5M4 9.5 8 13l4-3.5" transform="rotate(180 8 8)" />
  {:else if name === "stop"}
    <rect x="3.5" y="3.5" width="9" height="9" rx="1.75" fill="currentColor" stroke="none" />
  {:else if name === "warning"}
    <path d="M7.13 2.6 1.9 11.75c-.38.67.1 1.5.87 1.5h10.46c.77 0 1.25-.83.87-1.5L8.87 2.6a1 1 0 0 0-1.74 0Z" />
    <path d="M8 6.25v3M8 11.2h.01" />
  {:else if name === "sort"}
    <path d="M8 3.25v9.5M4.5 9.25 8 12.75l3.5-3.5" />
  {/if}
</svg>
