<script lang="ts">
  import { onMount } from "svelte";
  import {
    api,
    events,
    type AppInfo,
    type FragmentStatusDto,
    type SessionInfo,
    type StatusDto,
  } from "../../api";
  import Badge from "../../components/Badge.svelte";
  import Diagnostics from "../diagnostics/Diagnostics.svelte";

  interface Props {
    status: StatusDto | null;
    info: AppInfo | null;
    session: SessionInfo | null;
    busy: boolean;
    onlive: () => void;
    onorderdefaults: () => void;
    onappearance: () => void;
  }
  let { status, info, session, busy, onlive, onorderdefaults, onappearance }: Props = $props();

  let defaultBroker = $state("shoonya");
  let shoonyaLimit = $state(100);
  let kiteLimit = $state(100);
  let savingBroker = $state(false);
  let routingError = $state<string | null>(null);
  let fragmentStatus = $state<FragmentStatusDto | null>(null);

  function validLimit(value: number, fallback: number): number {
    if (!Number.isFinite(value)) return fallback;
    return Math.min(5000, Math.max(1, Math.trunc(value)));
  }

  async function loadRouting() {
    try {
      const [settings, fragments] = await Promise.all([
        api.brokerSettingsGet(),
        api.fragmentStatus(),
      ]);
      defaultBroker = settings.default_broker;
      shoonyaLimit = settings.shoonya_limit;
      kiteLimit = settings.kite_limit;
      fragmentStatus = fragments;
    } catch (error) {
      routingError = String(error);
    }
  }

  async function saveBroker() {
    savingBroker = true;
    routingError = null;
    try {
      const saved = await api.brokerSettingsSet({
        default_broker: defaultBroker,
        shoonya_limit: validLimit(shoonyaLimit, 100),
        kite_limit: validLimit(kiteLimit, 100),
      });
      defaultBroker = saved.default_broker;
      shoonyaLimit = saved.shoonya_limit;
      kiteLimit = saved.kite_limit;
      fragmentStatus = await api.fragmentStatus();
    } catch (error) {
      routingError = String(error);
    } finally {
      savingBroker = false;
    }
  }

  onMount(() => {
    void loadRouting();
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void events.onFragmentReady(() => {
      if (!disposed) void loadRouting();
    }).then((off) => {
      if (disposed) off();
      else unlisten = off;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });
</script>

<div class="stack">
  <div class="section">
    <h3>Workspace</h3>
    <div class="settings-actions">
      <button onclick={onorderdefaults}>
        <span class="settings-icon">#</span>
        <span>
          <strong>Order defaults</strong>
          <small>Lots, product, validity and default order type</small>
        </span>
      </button>
      <button onclick={onappearance}>
        <span class="settings-icon">◐</span>
        <span>
          <strong>Appearance</strong>
          <small>Themes, accents and live colour changes</small>
        </span>
      </button>
    </div>
  </div>

  <div class="section">
    <h3>Market data routing</h3>
    <div class="row" style="margin-bottom: 10px; align-items: flex-end">
      <label class="sort-picker">
        <span>Default broker</span>
        <select
          value={defaultBroker}
          disabled={savingBroker}
          onchange={(event) => {
            defaultBroker = event.currentTarget.value;
            void saveBroker();
          }}
        >
          <option value="shoonya">Shoonya / Finvasia</option>
          <option value="kite">Kite / Zerodha</option>
        </select>
      </label>
      {#if savingBroker}<span class="muted">Saving...</span>{/if}
    </div>
    <div class="row" style="margin-bottom: 10px; align-items: flex-end; gap: 10px">
      <label class="sort-picker">
        <span>Shoonya limit</span>
        <input
          type="number"
          min="1"
          max="5000"
          step="1"
          bind:value={shoonyaLimit}
          disabled={savingBroker}
        />
      </label>
      <label class="sort-picker">
        <span>Kite limit</span>
        <input
          type="number"
          min="1"
          max="5000"
          step="1"
          bind:value={kiteLimit}
          disabled={savingBroker}
        />
      </label>
      <button disabled={savingBroker} onclick={saveBroker}>Apply limits</button>
    </div>
    <p class="hint">
      Each broker has its own subscription budget (default 100 each). Lowering a limit
      immediately unsubscribes the excess; raising it takes effect on the next load.
    </p>
    <p class="hint">
      Underlyings are routed through <code>SCRIP.fragmentGroup</code> and
      <code>FRAGMENT_MAP</code>. Kite-mapped instruments stream from Kite when its session is
      accepted; otherwise they use this default broker. Existing subscriptions keep their route
      until the next reload.
    </p>
    {#if routingError}
      <p class="hint down">{routingError}</p>
    {/if}
    {#if fragmentStatus}
      <div class="row" style="margin-top: 10px">
        <Badge
          label={fragmentStatus.loaded ? "fragment map loaded" : "fragment map missing"}
          tone={fragmentStatus.loaded ? "ok" : "warn"}
          dot
        />
        <Badge label={`${fragmentStatus.underlyings} underlyings`} />
        <Badge label={`${fragmentStatus.fragments} fragments`} />
        {#if fragmentStatus.brokers.length > 0}
          <Badge label={fragmentStatus.brokers.join(", ")} />
        {/if}
      </div>
      {#if fragmentStatus.error}
        <p class="hint down">{fragmentStatus.error}</p>
      {/if}
    {:else}
      <p class="hint">Loading fragment map...</p>
    {/if}
  </div>

  <Diagnostics {status} {info} {session} {busy} {onlive} />
</div>
