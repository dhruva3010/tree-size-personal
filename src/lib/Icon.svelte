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
    | "sort"
    | "trash"
    | "copy"
    | "cut"
    | "paste"
    | "rename"
    | "reveal"
    | "path"
    | "check"
    | "close";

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
  {:else if name === "trash"}
    <path d="M2.75 4.25h10.5M6.25 4.25v-1.5h3.5v1.5M4 4.25l.6 8.6c.05.63.57 1.15 1.25 1.15h4.3c.68 0 1.2-.52 1.25-1.15l.6-8.6" />
    <path d="M6.75 7v4M9.25 7v4" />
  {:else if name === "copy"}
    <rect x="5.25" y="5.25" width="8" height="8.5" rx="1.5" />
    <path d="M10.75 5.25v-1.5c0-.83-.67-1.5-1.5-1.5h-5c-.83 0-1.5.67-1.5 1.5v5.5c0 .83.67 1.5 1.5 1.5h1" />
  {:else if name === "cut"}
    <circle cx="4.25" cy="11.75" r="1.75" />
    <circle cx="11.75" cy="11.75" r="1.75" />
    <path d="M5.3 10.3 12.5 2.25M10.7 10.3 3.5 2.25" />
  {:else if name === "paste"}
    <path d="M5.75 3.25h-1.5c-.83 0-1.5.67-1.5 1.5v8c0 .83.67 1.5 1.5 1.5h7.5c.83 0 1.5-.67 1.5-1.5v-8c0-.83-.67-1.5-1.5-1.5h-1.5" />
    <rect x="5.75" y="1.75" width="4.5" height="3" rx="1" />
  {:else if name === "rename"}
    <path d="m9.6 3.4 3 3M2.75 13.25l.6-3.1 7.4-7.4a1.4 1.4 0 0 1 2 0l.5.5a1.4 1.4 0 0 1 0 2l-7.4 7.4-3.1.6Z" />
  {:else if name === "reveal"}
    <path d="M9.25 2.75h4v4M13.25 2.75 7.5 8.5" />
    <path d="M11.75 9.5v2.75c0 .83-.67 1.5-1.5 1.5h-6c-.83 0-1.5-.67-1.5-1.5v-6c0-.83.67-1.5 1.5-1.5H7" />
  {:else if name === "path"}
    <path d="M6.75 9.25a2.75 2.75 0 0 0 3.9 0l2.1-2.1a2.75 2.75 0 0 0-3.9-3.9l-.6.6" />
    <path d="M9.25 6.75a2.75 2.75 0 0 0-3.9 0l-2.1 2.1a2.75 2.75 0 0 0 3.9 3.9l.6-.6" />
  {:else if name === "check"}
    <path d="m3.25 8.5 3 3 6.5-7" />
  {:else if name === "close"}
    <path d="m4 4 8 8M12 4l-8 8" />
  {/if}
</svg>
