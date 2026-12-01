<script lang="ts">
  import type { KiteStatusDto, StatusDto } from "../api";

  interface Props {
    status: StatusDto | null;
    routeWarning?: string | null;
    kite?: KiteStatusDto | null;
  }
  let { status, routeWarning = null, kite = null }: Props = $props();

  const sourceLabel = $derived(
    status ? { idle: "Idle", replay: "Replay", live: "Live" }[status.source] : "...",
  );
</script>

<footer class="statusbar">
  <span class:up={status?.connected} class:dim={!status?.connected}>
    <strong>{sourceLabel}</strong>
  </span>
  <span>backend <strong>{status?.backend ?? "..."}</strong></span>
  {#if kite?.ready}
    <span
      class:up={kite.connected}
      class:dim={!kite.connected}
      title={`Kite ${kite.session_state} - ${kite.subscribed} subscribed`}
    >
      <strong>kite</strong> {kite.connected ? "live" : "idle"}
    </span>
  {/if}
  <span>instruments <strong>{status?.instruments?.toLocaleString() ?? "0"}</strong></span>
  <span>watching <strong>{status?.watched ?? 0}</strong>/{status?.watch_limit ?? 0}</span>
  <span
    title={`Shoonya ${status?.subscribed_shoonya ?? 0}/${status?.limit_shoonya ?? 0}, Kite ${status?.subscribed_kite ?? 0}/${status?.limit_kite ?? 0}`}
  >
    subscribed <strong>{status?.subscribed ?? 0}</strong>/{status?.subscription_limit ?? 0}
  </span>
  <span title="Shoonya subscriptions">
    s <strong>{status?.subscribed_shoonya ?? 0}</strong>/{status?.limit_shoonya ?? 0}
  </span>
  <span title="Kite subscriptions">
    k <strong>{status?.subscribed_kite ?? 0}</strong>/{status?.limit_kite ?? 0}
  </span>
  <span>frames <strong>{status?.frames_total?.toLocaleString() ?? "0"}</strong></span>
  <span>rate <strong>{status?.frames_per_sec ?? 0}</strong>/s</span>
  {#if status && status.frames_error > 0}
    <span class="down">errors <strong>{status.frames_error}</strong></span>
  {/if}
  <span class="spacer"></span>
  {#if routeWarning}
    <span class="warn" title={routeWarning}>broker fallback</span>
  {/if}
  {#if status?.last_error}
    <span class="warn" title={status.last_error}>? {status.last_error.slice(0, 80)}</span>
  {/if}
  <span class="dim">h-finvasia {status?.build ?? ""}</span>
</footer>
