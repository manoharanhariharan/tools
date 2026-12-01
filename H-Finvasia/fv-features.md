# Finvasia / Shoonya "NorenTrader" (UFT) â€” Technology, Feed Architecture & Feature Inventory

> **Purpose of this document:** reverse-engineer the installed Finvasia trading terminal well enough to
> (a) understand where its performance bottlenecks come from and
> (b) drive a feature-parity migration onto the in-house stack (**Tauri 2 + Rust workspace + Svelte 5**).
>
> Every claim below is tagged:
> **[Observed]** = read directly from shipped files, metadata, logs or documentation on this machine.
> **[Inferred]** = reasoned from observed evidence, not directly proven.
> **[Unknown]** = not recoverable without runtime instrumentation or vendor assets.
>
> Analysis is static. No part of the application was executed.

---

## 1. Target identity

| Item | Value | Evidence |
|---|---|---|
| Product | Finvasia Live (Shoonya) trading terminal; internally **"UFT" / "Noren Trader"** | window/type names `UFTrader.*`, `NorenTrader.exe.config` [Observed] |
| Installer | Squirrel.Windows (delta packages, `Update.exe`) | `packages/*.nupkg`, `RELEASES`, `Squirrel.dll` [Observed] |
| Installed build | `app-2025.1.14` | folder name, `RELEASES` [Observed] |
| Main assembly | `Finvasia.exe` â€” .NET assembly name **NorenTrader**, file ver `1.0.8`, product ver `1.2.0` | PE metadata [Observed] |
| Signer / vendor | **KAMBALA SOLUTIONS PRIVATE LIMITED** | `FileVersionInfo.CompanyName` [Observed] |
| Manual copyright | "Â© 2022 Kambala Solutions Pvt Ltd" | `doc/uft_document.chm` [Observed] |
| Intended market | NSE / BSE / NFO / BFO / MCX / CDS; dealer + investor roles | config, logs, manual [Observed] |
| Runtime footprint | 1 process, ~7.6 MB entry EXE + ~90 DLLs | file listing [Observed] |

### 1.1 Code size (from PE/CLI metadata)

| Assembly | Types | Methods | Role |
|---|---:|---:|---|
| `Finvasia.exe` (NorenTrader) | 1,330 | 24,308 | app shell, all WPF windows/view-models, stores, DB |
| `NorenPlugin.dll` | 465 | 21,358 | **all wire messages (`OmsProtos.*`)** + plugin SDK + shared controls |
| `NorenApi.dll` | 107 | 709 | broker-channel API layer (Feed/Order/Req/TouchLine) |
| `CozyMQ.dll` | 32 | 182 | **socket message bus** (transport + framing + auth) |
| `CozyApi.NorenConnection` | â€“ | â€“ | device identity + license handshake |
| `NorenBluApi.dll` | 35 | 181 | BLU (bulk/line order) API |
| `NorenRTD.dll` | 42 | 157 | Excel RTD server |
| `NewsApi.dll` | 14 | 38 | news feed client |
| `Plugins/Charts.dll` | 57 | 457 | desktop charts + VWAP |
| `Plugins/EquitySipPlugin.dll` | 49 | 671 | equity SIP |
| `Plugins/MutualFundPlugin.dll` | 74 | 1,471 | mutual funds |

**This is a large, mature, single-process WPF monolith â€” not Electron and not a web app.**

---

## 2. Technology stack

### 2.1 Platform & UI

| Layer | Technology | Notes |
|---|---|---|
| Runtime | **.NET Framework 4.6.2**, AnyCPU (x86/x64 interop DLLs shipped) | `Finvasia.exe.config` `<supportedRuntime>` [Observed] |
| Language | C# (with WPF XAML), F# helper lib present (`FSharp.Core`) | [Observed] |
| UI toolkit | **WPF** + **DevExpress XPF v20.2** (grids, docking, ribbon, charts, gauges, printing, RichEdit, PDF) | `DevExpress.*.v20.2.dll` Ã—20 [Observed] |
| Theming | DevExpress `DXStyle`, `Office2019Black`, `Office2019Colorful` | [Observed] |
| Embedded browser | **Microsoft WebView2** (Chromium/Edge) for web charts & disclaimers | `Microsoft.Web.WebView2.*`, `Finvasia.exe.WebView2/EBWebView` [Observed] |
| Icons | `FontAwesome.WPF` | [Observed] |
| Installer | Squirrel.Windows + `DeltaCompressionDotNet`, `SharpCompress` | [Observed] |

### 2.2 Data & serialization

| Concern | Technology | Notes |
|---|---|---|
| **Wire serialization** | **protobuf-net** (`ProtoBuf`) | 317 `[ProtoContract]` types / **5,485 `[ProtoMember]` fields** [Observed] |
| Message model | `OmsProtos.*` namespace, ~300 message types | [Observed] |
| JSON | `System.Text.Json` + custom `NorenJsonUtil` | settings, scrip master, workspaces [Observed] |
| Local RDBMS | **SQLite** via `System.Data.SQLite` + **Entity Framework 6** | `SqlLiteDb`, `ScripsDb`, `ClientsDb` [Observed] |
| Crypto | `BouncyCastle.Crypto`; CozyMQ ships `AesGcm256` + `BCSHA256` | [Observed] |
| Excel/math | `ExcelFinancialFunctions` | option greeks / payoff [Observed] |
| QR / 2FA | `QRCoder` | TOTP/QR login [Observed] |
| Assembly rewriting | `Mono.Cecil` | property-grid/filter patching at boot [Inferred] |

### 2.3 Networking

| Concern | Technology |
|---|---|
| Market data + orders + requests | **Custom pub/sub message bus `CozyMQ` over raw TCP** (TLS-capable), not HTTP, not WebSocket |
| Transport features | LZ4 compression, AES-GCM-256, trie-based subscription keys, wildcard `*`, forward-all / round-robin, handshake, keep-alive, auto-reconnect |
| Web content | `HttpClient` to chart/news endpoints; WebView2 |
| Excel bridge | Named Pipes (`UFTrader.NamedPipeServer`) + COM RTD (`NorenRTD`) + XLL add-in (`AddIns/NorenLink.xll`) |

---

## 3. How live market data is actually fetched

This is the part that matters most for a rewrite.

### 3.1 It is not REST polling and not a WebSocket

The terminal opens **six separate persistent TCP sockets** to the broker at login. Each socket is a
`CozyMQ` "device" with its own purpose and port. Ports observed in a real session log:

```
08:58:00 COZY  UFT tcp://tws.shoonya.com:56005 is disposed
08:58:00 COZY  UFT:FN131465 starts with tcp://tws.shoonya.com:56001
08:58:00 COZY  REQUEST  tcp://tws.shoonya.com:5809 is connected
08:58:00 COZY  TCHLINE  tcp://tws.shoonya.com:5813 is connected
08:58:00 COZY  ORDER    tcp://tws.shoonya.com:5801 is connected
08:58:00 COZY  FEED     tcp://tws.shoonya.com:5817 is connected
```
(source: `%APPDATA%\NorenTrader\<endpoint>_<key>_<user>\SessionLogs\*.txt`)

| Logical channel | Default port | Purpose | Code owner |
|---|---:|---|---|
| **UFT / control** | 56005 | session + config bootstrap (`NORENUI_CONNECTION_ENDPOINT`, key `FINLIVN_2FA`) | `CozyApi.NorenConnection` |
| **UFT app** | 56001 | app-level device registration, global-IP/SSL negotiation | `NorenApiMain` |
| **FEED** | 5817 | market-watch tick stream, IV feed, auction feed, lagged feed | `NorenApi.FeedBroker` |
| **TCHLINE** | 5813 | touchline / depth (5-level & 20-level) stream | `NorenApi.TouchLineBroker` |
| **ORDER** | 5801 | order entry, modify, cancel, square-off, order/trade push | `NorenApi.OrderBroker` |
| **REQUEST** | 5809 | request/response RPC: login, limits, positions, holdings, masters, admin | `NorenApi.ReqBroker` |

Splitting channels this way is deliberate: a burst of ticks on FEED cannot delay an order on ORDER.

### 3.2 The protocol on the wire

```
â”Œâ”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”   1. TCP connect (plain tcp:// or ssl://)      â”Œâ”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”
â”‚  Client  â”‚ â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â–¶  â”‚  CozyMQ bus â”‚
â”‚ CozyMQ   â”‚   2. handshake + device identity               â”‚   broker    â”‚
â”‚          â”‚   3. license check (CMD_LICENSE_CHECK)         â”‚             â”‚
â”‚          â”‚   4. SUB <trie.key> / R REG / R HND            â”‚             â”‚
â”‚          â”‚ â—€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€   â”‚             â”‚
â”‚          â”‚   5. framed messages: control char + payload   â”‚             â”‚
â””â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”˜                                                â””â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”˜
                          payload = protobuf-net(OmsProtos.*)
```

**Framing / control plane** (string constants recovered from `CozyMQ.dll`) [Observed]:

- control messages: `R SUB`, `R UNSUB`, `R REG`, `R UNREG`, `R HND`, `R UNHND` (request/response
  variants are distinguished by control chars `COZY_CONTROL_MESSAGE_REQUEST/RESPONSE/ENDRESPONSE/ELSEMESSAGE/HANDOVERMSG`).
- subscription keys are **trie paths** joined by `COZY_TRIE_SUB_DELIMETER`, with a wildcard
  `COZY_TRIE_ANY_CRITERIA` (`*`).
- forwarding modes: `fwd_all`, `round_robin`.
- compression / crypto markers: `COZY_ENCRYPT_TYPE_LZ4_COMPRESS`, `AesGcm256`, `BCSHA256`.
- bounded buffers: `COZY_DEVICE_READBUFFER_LEN`, `COZY_PAYLOAD_MAX`, `COZY_NUM_512_K`, `COZY_NUM_1_K`.

**Application keys** are *not* opaque integers â€” they are short ASCII codes prefixed on the payload.
Recovered from `NorenApi.dll` [Observed], e.g.:
`swPlcOrd` (place), `swModOrd`, `swCanOrd`, `swSqrOff`, `crAuthUsr` (login), `crGtPrms` (limits),
`crGtHolInf` (holdings), `crGtProflst`, `whiOrdGtHsty` (order history), `smGtInf` (scrip info),
`OSW_UPD` / `OSW_FILL` / `OSW_ANC` (order/trade push), `EXCH_MSG`, `ADMIN_MSG`, `REQ_LMT`, `UI_MSG`.

**Payload types** [Observed] â€” key market-data messages in `OmsProtos`:

| Message | Meaning |
|---|---|
| `MktFeed`, `Marketfeed`, `MktScrip`, `Scripupdate` | LTP / volume / OHLC / OI tick |
| `DepthLevel`, `Depth20`, `ExtendedDepth` | 5-level and 20-level book |
| `OhlcObj`, `Impvol`, `Indexdata` | OHLC blobs, implied vol, indices |
| `StreamMsg`, `MessageStreamAlerts` | streamed alert envelopes |
| `Scripdetails`, `CompanyData`, `DerivativeAnalysisItem` | fundamentals / analytics |
| `OrderAck`, `TradeMsg`, `Ack`, `Limits`, `Holdings`, `Positions*` | order & account state |
| `MagBasket*`, `BasketOrder*`, `AlgoExecutor*`, `BluBroadcast*`, `SipBasket` | basket/algo/BLU/SIP products |

### 3.3 Subscription lifecycle

1. A scrip is added to a market-watch group â‡’ `FeedBroker.SubscribeFor_MW_Update(exch, token, bool)`
   and (for depth) `TouchLineBroker.SubscribeFor_DEPTH_Update(...)`.
2. Sectional extras attach themselves: `SubscribeFor_IV_Updates`, `AddExchStatusSubscription`,
   `AddExchMessageSubscription`, `AddAuctionFeedSubscription`, `AddLaggedFeedSubscription`.
3. Active subscriptions are tracked in a "sub store" keyed by scrip, so duplicates are suppressed
   (`NorenDeviceCb.IsAlreadySubbed`, `AddToSubStore`, `FindAndRemove`).
4. On reconnect (`OnBeginReconnect` â†’ `OnReconnected`) the client **re-sends every subscription and
   registration** (`ReconSubscriptions`, `ReconRegistration`) and can fail over to a backup server
   (`SwitchToBackup`, `ConnectToBackupServer`).
5. A broker-side cap applies. Observed log: `Max Watch Scrips Limit : 30` and
   `Max Watch Scrips Sub Limit reached`. [Observed]

### 3.4 Client-side fan-out into the UI

```
CozyMQ socket thread
   â””â”€ CozyDeviceCallback.Process()                 // decode frames
        â””â”€ NorenApi.NorenDeviceCb.OnElseMsgNotify  // route by key
             â”œâ”€ FeedBroker / TouchLineBroker       // MW & depth
             â”œâ”€ OrderBroker                        // order/trade pushes
             â””â”€ ReqBroker                          // request responses
                  â””â”€ NorenApiNotify.On*Response     // typed callbacks
                       â””â”€ MarketWatchStore.UpdateScripInfo()
                            â”œâ”€ FeedScripWatcher / DepthScripWatcher   // dedupe + merge
                            â””â”€ MTObservableCollection<T>.RaisePropertyChanged
                                 â””â”€ DevExpress GridControl (WPF binding)
```

`MTObservableCollection<T>` + `SequencingService` exist specifically to marshal multi-threaded tick
mutation onto the UI thread without throwing. [Observed types; threading detail Inferred]

---

## 4. Local storage & runtime footprint

Root: `%APPDATA%\NorenTrader\` (per-endpoint/per-user subfolder) [Observed]

```
AppSettings.json                    last user, theme, device-remember flag
<endpoint>_<key>_<user>\
  ScripsData\SD_CS06\ScripsData.json   90.8 MB  â† full instrument master (~131k scrips)
  UserSettings\US_CS01\UserSettings.json  workspace/grid/colour/order prefs
  UFT_Workspace\WS_CS01\Workspace1.xml    dock layout (DevExpress, ~430 KB)
  UFT_Workspace\BarLayout.json, rbnSettings.xml, LocData.json
  MutualFundLayout\*.xml, VWapPlugin\VwapLayOut.xml
  SessionLogs\SessionLog*.txt             1 MB â€“ 10.5 MB per session  â† see Â§6.1
```

Scrip-master counts recorded in user settings [Observed]:

| Exchange | Scrips |
|---|---:|
| NFO | 94,225 |
| NSE | 13,071 |
| BSE | 12,748 |
| BSTAR | 10,446 |
| BFO | 582 |
| **Total** | **â‰ˆ131,072** |

Every scrip record carries ~35 fields (ISIN, lot size, tick size, price precision, expiry, strike,
option type, underlying token, spread legs, SIP min/max â€¦).

---

## 5. Feature inventory (migration scope)

Derived from the shipped manual (`uft_document.chm`, 20 chapters) **cross-checked against actual
window/view-model/API names in the binaries**, so this is not just marketing copy.

Legend â€” **P0** = required for a tradeable MVP Â· **P1** = expected by active traders Â· **P2** = niche/dealer Â· **P3** = defer.

### 5.1 Market data & discovery

| # | Feature | What it does | Internals | Pri |
|---|---|---|---|---|
| M1 | **Market Watch (multi-group)** | multiple named watch groups, predefined + user groups, add/remove/reorder scrips, column chooser, separators | `MarketWatch`, `MarketWatchStore`, `PreDefGrpItem` | P0 |
| M2 | **Quick scrip search** | instant symbol/ISIN/company search with expand + near-symbol matching | `ScripsDb.ExecuteSymbolSearchQuery / ExecuteIsinSearchQuery / FindNearSymbol` | P0 |
| M3 | **Snap Quote** (`F6`, `Alt+F6`) | detailed quote panel, customisable fields, compact mode | `SnapQuoteWindow/VM`, `SnapQInstStore` | P0 |
| M4 | **Market depth (5 / 20 level)** | bid/ask ladder, order-book pressure | `MarketDepth`, `_20DepthWindow`, `DepthLevel`, `Depth20` | P1 |
| M5 | **Floating scrip view / favourites** | always-on-top mini quotes, persists when minimised | `FavScripWindow`, `FavScripStore` | P1 |
| M6 | **Index watch + spot-rate bar + title-bar indices** | index list, floating spot rates, add to title bar | `IndexWatch`, `SpotRates`, `IndxBarCtrl` | P1 |
| M7 | **Option chain** (`Ctrl+Shift+O`) | chain by expiry/strike with greeks & OI | `OptionChainWin`, `OptionChainViewModel`, `OpChainItem` | P0 |
| M8 | **Derivatives chain / implied vol / FOI snap** | futures+options ladder, IV table, FII/OI view | `DerChainWin`, `ImpVolWindow`, `FOI_SnapQuoteWin` | P2 |
| M9 | **Top-N movers** | gainers/losers by LTP, volume, value; EQ/BL and FO groups | `TopN`, `topNConstants` | P1 |
| M10 | **VWAP stats** | per-scrip VWAP panel | `VwapControl`, `VwapViewModel` | P2 |
| M11 | **Pivot levels** | classic pivot point table | `ScripPivotsWin` | P2 |
| M12 | **Scanners** | server-defined scanner groups/lists | `ScannersWin`, `ScannersViewModel` | P2 |
| M13 | **Market / exchange status** | exchange open/close & segment status | `MarketStatusWin`, `ExchStatusInfo` | P1 |
| M14 | **Exchange messages** | live broadcast ticker from exchanges | `ExchMessageWin`, `EXCH_MSG` key | P1 |
| M15 | **News** | broker news feed + popup | `NewsWin`, `NewsPopup`, `NewsApi.dll` | P2 |

### 5.2 Order management

| # | Feature | What it does | Internals | Pri |
|---|---|---|---|---|
| O1 | **Normal order entry** (`F1` buy / `F2` sell) | LIMIT / MARKET / SL-L / SL-M; product & duration; disclosed qty; remarks; inline depth; amountâ†’qty calc; order-margin check | `OrderEntry`, `OrderEntryViewModel`, `PlaceOrderParams` | P0 |
| O2 | **Products** | CNC, MIS, NRML, MTF (cash); MIS, NRML (F&O); CO, BO | `ProductLib`, `UI_*`/`LIB_*` constants | P0 |
| O3 | **AMO** (`Ctrl+F1/F2`) | after-market orders with in-window indicator | `AMO` consts, `PlaceOrderParams` | P1 |
| O4 | **Cover Order** (`Shift+F1/F2`) with trailing SL | entry + mandatory SL, trail | `CoverOrderEntry`, `CoverOrderEntryViewModel` | P1 |
| O5 | **Bracket Order** (`Shift+F3/F4`) with trailing SL | entry + target + SL | `BracketOrderEntry(ViewModel)` | P1 |
| O6 | **Trigger / GTT orders** (`Ctrl+Shift+F1` multi-leg) | condition-based orders, day or till-triggered | `TriggerOrderEntryWin`, `TriggerOrderBookViewModel` | P1 |
| O7 | **SOR (smart order routing)** (`Ctrl+F3/F4`) | price-best routing across venues | `SorOrderEntry`, `SorOrderEntryViewModel`, `SorOrderParams` | P2 |
| O8 | **Basket orders** (`Ctrl+B`) | create/place baskets; import/export to file; AMO baskets; spread baskets; rebalance; recalc | `BasketOrderWindow`, `SpreadBasketOrderWindow`, `BasketOrderParams` | P1 |
| O9 | **Slicing** | split one order into N slices or by qty, then fire | `SliceOrderWindow`, `ImmediateSliceOrder`, `OrdSlicer` | P1 |
| O10 | **Multi-leg order** (`Ctrl+Shift+F1`) + ML order book (`Ctrl+Shift+F3`) | leg-based strategies | `MultiLegOrderEntry`, `MLCompOrdBook` | P2 |
| O11 | **OFS order entry/book** | OFS (offer for sale) workflow | `OFSOrderEntry`, `OFSBook` | P3 |
| O12 | **Block / negotiated trades (CNT)** | block order entry + CNT order & trade books | `BlockOrderEntry`, `CNTOrderBook`, `CNTTradeBook` | P3 |
| O13 | **Iceberg & option-straddle algos** | server-side algo entry, algo order book, assign algo | `AlgoIceBergOrderEntry`, `OptionStraddleWin`, `AlgoOrderBook`, `AlgoExecutor*` | P2 |
| O14 | **TPIN validation** | exchange TPIN prompt for sell | `TPinValidationwin` | P2 |
| O15 | **Order authorisation / accept-reject** | dealer-maker approval flow | `OrderAuthWindow`, `AcceptRejectViewModel` | P3 |

### 5.3 Books, positions & P&L

| # | Feature | Details | Internals | Pri |
|---|---|---|---|---|
| B1 | **Order book** (`F3`) | split open/closed; 29 documented columns (Noren order id, ExchOrderID, status, fill qty, open qty, trigger, product, duration, user, client, rej reason, remarks, stop/profit/trail price, SNO order id, LocId, state) | `OrderBook`, `OpenOrdBook`, `CompOrdBook` | P0 |
| B2 | **Trade book** (`F8`) | fill id, exch order id, qty, fill price, user, client, report type | `FillBook`, `TradeMsg` | P0 |
| B3 | **Positions** (`F11`) | 22 documented fields incl. day/CF buy-sell qty & amount, avg prices, LTP, MTOM, P&L | `PositionsWindow`, `PositionsItem` | P0 |
| B4 | **Square-off** | multi-select square-off per position | `SendSqrOffOrder` | P0 |
| B5 | **Net position book** (`Alt+F6`) | real-time dealer net positions | `DealerNetPositionsWindow`, `DlrNetPosViewModel` | P2 |
| B6 | **Order history** | per-order audit trail | `OrderHistoryWindow`, `whiOrdGtHsty` | P1 |
| B7 | **Product conversion** (`Ctrl+Shift+â€¦`) + conversion report | MISâ†”CNC/NRML | `PositionConversion`, `ProductConversionBook` | P1 |
| B8 | **Holdings** (`Alt+F9`) | demat holdings; dealer view is read-only | `RedViewHoldings`, `ScripwiseHoldings` | P0 |
| B9 | **Limits / margins** (`Ctrl+Shift+V` view, `Ctrl+Shift+U` update) | limits, margin used, margin available | `RedViewLimitWindow`, `RedSetLimitsWindow`, `SingleViewLimitWin` | P0 |
| B10 | **Order margin / basket margin / span** (`Ctrl+Shift+L`) | pre-trade margin check, basket & SPAN calculator | `SpanCalculator`, `NOREN_REQ_GET_ORDER_MARGIN`, `npcCalSpan` | P1 |
| B11 | **Add holdings / T1 holdings / non-POA** | manual holding credit flows | `AddHoldingsWindow`, `AddT1HoldingsWindow`, `AddNonPOAHoldings` | P2 |
| B12 | **Report generator** (`Ctrl+Shift+R`) | parameterised reports, CSV export | `ReportGeneratorWindow`, `CsvExporter` | P2 |

### 5.4 Analytics & charting

| # | Feature | Details | Pri |
|---|---|---|---|
| A1 | **Desktop charts** (`Shift+C`) | DevExpress chart with 19 indicators: SMA, EMA, TEMA, TRIX(MA), WMA, Median/Typical/Weighted-Close price, ATR, CCI, DPO, Mass Index, MACD, ROC, RSI, StdDev, Chaikin Volatility, Williams %R, Linear Regression | P1 |
| A2 | **Web charts** | TradingView / ChartIQ via WebView2 (`NORENUI_WEBCHART_ENDPOINT`, `chartiq.html`, `PREF_CHART_IQ`) | P1 |
| A3 | **Option greeks & payoff** | Black-Scholes greeks, payoff graph, sum payoff, Greek neutralizer, vol smile | P1 |
| A4 | **Option calculator / yield calculator / issue-cap calculator** | utility calculators | P2 |
| A5 | **VWAP / volume-history / price-history** | historical series | P3 |
| A6 | **Margin basket / theme basket (MAG)** | create/modify/rebalance/recalc theme baskets | P3 |

### 5.5 Alerts & notifications

| # | Feature | Details | Pri |
|---|---|---|---|
| N1 | **Scrip alerts with GTT** | condition builder, day-valid or till-triggered, alert window | P1 |
| N2 | **Position alerts** | server push/pop position alerts | P2 |
| N3 | **Circuit-limit alerts** | price-band breach notice | P3 |
| N4 | **UI messages** | research calls, admin messages, trading calls (`UI_MSG`) | P1 |
| N5 | **Toasts + sound** | per-message-type toast/sound config | P1 |
| N6 | **Notification centre** | aggregated notification window | P1 |
| N7 | **Multi-popup place order** | popup that can place an order inline | P3 |

### 5.6 Account, login & dealer/admin (RMS)

| # | Feature | Details | Pri |
|---|---|---|---|
| S1 | **Login with 2FA/TOTP** | user id + PIN/password + OTP/TOTP; QR-based auth; password reset/forgot flow | P0 |
| S2 | **Multi-account / client switching** | dealer acts on behalf of clients, account groups, default client id | P1 |
| S3 | **App lock** (`Ctrl+W`) | PIN re-entry, lock interval pref | P1 |
| S4 | **Change password** (`Ctrl+Shift+F9`) | | P1 |
| S5 | **Entity manager** (`Ctrl+E`) | users, dealers, accounts, investors, roles, regions, brokers CRUD | P3 |
| S6 | **Role manager / online users / client sets** | entitlement management | P3 |
| S7 | **RMS: exclusion list, auto square-off, expiry square-off, re-generate orders, SNO close** | risk controls | P3 |
| S8 | **RMS: risk blocks, scrip baskets (margin/allowed/restricted), scrip groups & rules** | dealer risk config | P3 |
| S9 | **RMS: broker-level funds, BOD allocation, T1 margin drop, online allocation** | fund allocation console | P3 |
| S10 | **RMS violations / OTR report / eDIS (REP) report** | compliance artefacts | P2 |
| S11 | **BLU (basket-line/underline bulk execution)** | line book, underline, IOI book, manual fills, aggregated fills, spread, upload, reassign, colour customisation | P3 |
| S12 | **IVR call session** | outbound call workflow | P3 |

### 5.7 Wrappers / integrations

| # | Feature | Details | Pri |
|---|---|---|---|
| X1 | **Excel link (NorenLink)** | XLL add-in (`AddIns/NorenLink.xll`) + RTD server (`NorenRTD.dll`) + named-pipe transport; quote functions and order push from Excel | P2 |
| X2 | **Plugin SDK** | `Plugins/*.dll`, `IUFTPlugin` + `INorenApi`/`IUFTActions`/`IOrderApi`/`IReqApi`; ribbon menu, shortcut, `LoadonLogin`, `HideInRibbon`, plugin settings store | P3 |
| X3 | **Workspaces** | save/apply named dock layouts (`Workspace1.xml`) | P1 |
| X4 | **UI preferences** (`Ctrl+P`) | themes, fonts, title-bar items, floating windows, order defaults per exchange, colours, notify, workspace | P0 |
| X5 | **Shortcut manager** | user-rebindable hotkeys (`UFTShortcuts`, `ShortcutsMgrWin`) | P1 |
| X6 | **CSV export / import** | books & baskets | P1 |
| X7 | **Web links window** | external exchange site links (`WebLinksData.xml`) | P3 |
| X8 | **Diagnostics / debug console / perf monitor (`F12` logs)** | counters, socket meters, memory info | P1 |
| X9 | **Self-update** | Squirrel delta updates (`UpdateManager`) | P0 |

### 5.8 SIP / mutual funds (plugin-driven)

| # | Feature | Details | Pri |
|---|---|---|---|
| P1 | **Equity SIP** | daily/weekly/monthly baskets registered as SIP; SIP book; create/close/open/history | P2 |
| P2 | **Mutual funds** | MF watch groups, search, purchase, redeem, SIP entry, order books (normal + SIP), holdings, mandate id | P2 |

---

## 6. Performance bottlenecks â€” evidence and root causes

### 6.1 Exchange-message flood (largest single hot spot) â€” **[Observed]**

Log-channel census from two real sessions:

| Session | Total lines | `EXCH MSG` lines | Share |
|---|---:|---:|---:|
| 2025-10-14 | 58,642 | 57,840 | **98.6 %** |
| 2025-10-23 | 64,595 | 63,653 | **98.5 %** |

The stream is dominated by per-scrip price-band notices, e.g.
`MCX : DPL Update - The Daily Price Limit for NATGASMINI 24Oct2025 260.0 PE has been updated to 0.05 - 18.25`
â€” often the *same* contract at sub-minute intervals.

**Root cause:** every `EXCH_MSG` is written synchronously to a session log file, forwarded to the
`ExchMessageWin` view, *and* themed as an alert. Cost scales with message volume, on the UI thread
path, with no backpressure or coalescing.
**Migration fix:** bounded ring buffer per channel; batch flush every 250 ms; virtualise the viewer;
coalesce DPL updates to last-value-wins per (exch, symbol).

### 6.2 90.8 MB single-line JSON instrument master â€” **[Observed file / Inferred parse]**

`ScripsData.json` = one JSON **array** (one physical line) of â‰ˆ131,072 objects Ã— ~35 fields.
Loading it means: read 90.8 MB â†’ `JsonSerializer` materialise ~131k POCOs â†’ build lookup
dictionaries. That is hundreds of MB of transient allocation and seconds of paused startup, every
cold start, and it is re-validated against per-exchange `UpdTime`/`ScripCount` stamps.
**Migration fix:** ship a binary master (framework-coded / bincode / FlatBuffers), or SQLite with
indexes on `(exchange, token)`, `unique_key`, `symbol`, `isin`; memory-map it; load lazily per
exchange. Expected: startup tens of seconds â†’ **<1 s**.

### 6.3 One UI thread for everything â€” **[Observed architecture]**

WPF + DevExpress `GridControl` bound directly to `ObservableCollection` tick objects. `MTObservableCollection`
and `SequencingService` demonstrate the authors marshalling concurrent tick writes back to the
dispatcher. Every property change raises `PropertyChanged` â†’ grid cell invalidation â†’ layout/measure.
**Migration fix:** decouple ingest from render. Rust actor per channel â†’ coalescing store (latest
value per scrip, 30â€“60 Hz) â†’ push **deltas** to UI; render with virtualised rows
(tanstack-virtual / AG Grid) and repaint only visible cells.

### 6.4 Per-scrip subscription churn â€” **[Observed]**

`SessionLog20251106T160510.txt` shows an option-chain open producing, *per strike*, an IV
subscription **+** a touchline subscription **+** a `Get Scrips Info` request:

```
04:04:18.5040 PM,FEED,   Subscribed for IV Scrip: 40123|NFO
04:04:18.5040 PM,TCHLINE,Subscribed for Broadcast 40123|NFO
04:04:18.5040 PM,REQUEST,Request sent for Get Scrips Info : NFO|40123
04:04:18.5040 PM,INFO,   Max Watch Scrips Sub Limit reached
```

A full chain = hundreds of round trips; the broker cap (observed 30) is hit almost immediately, and
the UI shows a truncated chain. Each subscribe also allocates in the sub-store (linear `FindAndRemove`
scan per removal).
**Migration fix:** batch subscribe (`SUB` accepts `string[]`), diff-and-commit watch sets on group
change instead of per-scrip calls, cache scrip info locally from the master, and surface a clear
"subscription budget" indicator instead of silently failing.

### 6.5 Unbounded in-memory books & logs â€” **[Inferred from types]**

`OrdersStore`, `TradesStore`, `CNTOrdersStore`, `MultiLeg`/`OFS` stores keep the whole day in memory
with no eviction; `SessionLogs` grow to 10.5 MB **per session** as plain text (retained indefinitely in
`SessionLogs/`). Multi-day uptime â‡’ monotonic memory growth; no rotation policy observed.
**Migration fix:** bounded structures, ring buffer for logs, rotation + retention, structured
`tracing` with sampling instead of full-text echo.

### 6.6 Synchronous JSON settings I/O per preference â€” **[Inferred]**

`AppSettings.json`, `UserSettings.json` (per-grid keys `GRID_*`), `ColumnProfileLog.txt` (41 KB of
appended profile events) are rewritten through plain file I/O, and settings are keyed per
grid/column. Column chooser / workspace save touches many small files.
**Migration fix:** single typed config store, debounced atomic writes, one coalesced document.

### 6.7 Legacy runtime ceilings â€” **[Observed]**

.NET Framework 4.6.2 (2016) with WPF: no modern JIT/SIMD improvements, no `Span`-first parsing,
`gen0` GC pressure from `string`-heavy JSON and per-tick boxing. DevExpress **v20.2** is six major
versions behind. Any rewrite gets these wins for free.

### 6.8 Additional structural notes

- Startup performs assembly rewriting (`Mono.Cecil` shipped) and plugin scanning from `Plugins/`,
  plus `LoadLinkToExcelAddin.exe` / `LinkToExcelInstaller.exe` side processes.
- `Assets/Tools/Profiler/RefLayout.xml` is **1.18 MB** of reference layout loaded by
  `ColumnProfileApp.exe` for column profiling â€” a sign that grid layout is a known pain point.
- Six sockets each with independent reconnect + re-subscribe storms can produce a thundering-herd on
  reconnect. **[Inferred]** Backoff/jitter was not observed; `Reconnect` strings exist but intervals
  are not static-readable.

---

## 7. Migration blueprint (target: in-house Tauri 2 + Rust + Svelte 5)

The house pattern already in `H-Remote` (Tauri 2 shell + `hr-*` Rust workspace crates + Svelte 5/Vite
UI + Fluent i18n + `tracing`) fits this product well: the performance-critical part is a socket
ingest + state machine, not UI.

### 7.1 Proposed crate layout

```
crates/
  fv-core          domain types, Paise money type, SymbolKey, errors, clocks
  fv-feed          Shoonya WS protocol: frame parsing, diff-merge, subscribe batching,
                   tokio-tungstenite transport + offline replay source
  fv-master        instrument master (Mongo-backed, memory-indexed) + search
  fv-store         MongoDB repositories: snapshots, trackers, orders, settings
  fv-engine        coalescing tick store, submission-budget planner, watch-set diffing
  fv-market        REST client for the few things Mongo cannot answer
  fv-analytics     greeks, payoff, VWAP, pivots, margin/span
  fv-bridge        Tauri commands + batched delta event channel
src-tauri/         thin shell: window mgmt, commands, global shortcuts, updater
ui/                SvelteKit/Svelte 5 + Vite; virtualised grids
```

> **Replaces the earlier CozyMQ plan.** `fv-protocol` (protobuf/CozyMQ reimplementation) is dropped.
> It was blocked on 5,485 unrecoverable field numbers and a vendor licence question; the official
> Shoonya WebSocket removes both problems. See Â§7.6 and Â§12.

### 7.2 Technology mapping

| Legacy | Replace with | Why |
|---|---|---|
| .NET Framework 4.6.2 | Rust 1.85+ (stable, `rust-version` pinned) | no GC pauses, `Span`, zero-copy parsing |
| WPF + DevExpress XPF 20.2 | Svelte 5 + Vite; virtualised grid (`tanstack-virtual`, AG Grid Community) | remove licensing + dispatcher coupling |
| DevExpress charts (19 indicators) | `lightweight-charts` (TradingView OSS) + Rust indicator crate | already matches the web-chart UX they ship |
| WebView2 host | Tauri webview (same engine, no separate host process) | one less runtime |
| protobuf-net + `OmsProtos` | `serde` + typed frame enums (JSON, diff-merged) | documented contract, no schema recovery needed |
| CozyMQ client | `tokio-tungstenite` over `wss://` | standard, TLS by default, one connection |
| `System.Text.Json` @ 90.8 MB | **MongoDB `INSTRUMENT` / `FINVASIA_SYMBOL` already local** + in-process index | no 90 MB parse at all; see Â§7.9 |
| SQLite + EF6 | MongoDB (existing local instance) + explicit repository layer | data already exists; see Â§7.9 |
| `MTObservableCollection` + `SequencingService` | coalescing tick store + 30â€“60 Hz delta frame | batch instead of per-tick dispatch |
| `tracing`-free text logs | `tracing` + `tracing-appender` + rolling retention | structured, sampled |
| Squirrel.Windows | Tauri updater (`tauri-plugin-updater`) | signed delta updates |
| `NamedPipeServer` + RTD/XLL | keep a narrow named-pipe bridge; Excel add-in as separate optional deliverable | P2/P3 |
| Plugin SDK (`IUFTPlugin`) | Rust `trait FvPlugin` + optional WASM plugins | sandboxed, versioned |
| DevExpress docking | `dockview` / `golden-layout` | save/restore layouts as JSON |

### 7.3 Hard problems to plan for

1. **~~Wire-schema recovery~~ â€” no longer blocking.** Replaced by the documented Shoonya WS contract
   (`t:"a"` / `t:"tk"` / `t:"tf"` / `t:"om"`). The 317 `[ProtoContract]` / 5,485 `[ProtoMember]` figures
   remain useful only if the vendor later grants a supported CozyMQ integration.
2. **Order-update head-of-line blocking.** One WS socket carries quotes *and* order updates (Â§7.6).
   Mitigation is designed in, not retrofitted: `t`-field fast path before full deserialize.
3. **~~Broker integration is contractual~~ â€” resolved by decision.** Use the official API. See Â§12.
4. **Local MongoDB is on 4.4.2 (EOL).** Driver compatibility and a server-upgrade path must be
   planned; the app must degrade gracefully when Mongo is absent (developer laptops, CI).
5. **Observability first.** Instrument the existing app (`.NET` counters / ETW) for a baseline on
   Â§6.1â€“6.6; instrument the new core from day one (`tracing` spans + counters).

### 7.4 Suggested delivery phases

| Phase | Scope | Exit criteria |
|---|---|---|
| 0 | `fv-core` + `fv-feed` protocol/merge/replay; no network needed | replay fixture produces merged quotes; tests green |
| 1 | Live WS ingest + Mongo master read + coalescing engine; headless `fv-cli` | 500 scrips, p99 tickâ†’delta < 50 ms, < 150 MB RSS |
| 2 | P0 UI: login, market watch, snap quote, order entry, order/trade/position books, limits | side-by-side with old terminal |
| 3 | P1: depth, option chain, alerts, baskets, slicing, CO/BO, workspaces, settings, toasts | daily-driver parity for one trader |
| 4 | P2: charts + greeks/payoff, top-N, mutual funds, equity SIP, Excel bridge (Windows-only, optional) | feature-parity sign-off |
| 5 | P3: dealer/RMS/BLU/entity admin, plugin SDK | only if dealer desks are in scope |

### 7.5 Non-goals unless explicitly requested

Dealer/RMS back-office (entity manager, role manager, broker-level funds, BOD allocation, risk
baskets, BLU line/IOI trading, IVR) is a *separate product surface* already served by the vendor's
web back-office. Migrating it is a multi-quarter effort on its own.

### 7.6 Transport trade-off â€” CozyMQ bus vs official WebSocket

**[Observed]** legacy transport Â· **[Documented]** Shoonya API Â· **[Estimated]** cost figures.

| Dimension | CozyMQ (observed) | Shoonya WS (documented) | Impact |
|---|---|---|---|
| Framing | raw TCP, binary | TLS + WS frames | **+~50 B/msg** (~30 % on a 150 B tick) |
| Payload | protobuf-net | JSON, 2-char keys, **diff-only after snapshot** | 3â€“8Ã— more bytes |
| Order channel | **dedicated socket :5801** | shared with the tick feed | **worse p99** |
| Connections | 6 independent sockets | **1 per session (hard rule)** | simpler, but coupled |
| Reconnect | 6-way re-subscribe storm | 1 reconnect + re-subscribe | **better** |
| Encryption | `tcp://` â€” plaintext in the observed logs | `wss://` â€” TLS | **better** |
| Order throughput cap | not published | **~10 req/sec** | **dominates all other terms** |

**Verdict: yes, the wire is measurably slower â€” and it does not matter, except for order-ack tail
latency, which is designed around.**

The `~10 req/sec` order limit is the binding constraint. At that ceiling, a 2 ms vs 0.2 ms parse
difference is noise next to the broker OMS â†’ exchange â†’ ack round trip (tens of ms).

**Why JSON is not a problem here.** The feed is diff-streamed, not full-payload:

| Frame | Meaning | Approx size |
|---|---|---|
| `t:"tk"` | full snapshot, once per subscribe | ~300â€“400 B |
| `t:"tf"` | **only changed fields** | ~60â€“150 B |
| `t:"om"` | order lifecycle event | ~250â€“400 B |

Measured on this machine with the implementation in `crates/fv-feed` (`fv-cli bench`, release build):

| Stage | Rate | Per frame |
|---|---|---|
| classify (`t` fast path) | 105,235,464 ops/s | **0.01 Âµs** |
| parse only | 266,451 ops/s | 3.75 Âµs |
| parse + merge into `QuoteBook` | 225,849 ops/s | 4.43 Âµs (46.8 MB/s) |

At 5,000 frames/s the whole market-data path costs **4.43 Âµs Ã— 5,000 â‰ˆ 22 ms of CPU per second,
about 2 % of one core**. The order-frame fast path is effectively free, which is precisely what
protects ack latency. (The earlier estimate of <0.5 % was optimistic; the measured figure is still two
orders of magnitude below what the legacy dispatcher + logging path consumed.)

**The three risks, with the mitigation that is now implemented in `crates/fv-feed`:**

1. **Head-of-line blocking (the real one).** Order updates share the socket with ticks.
   â†’ *Fast-path routing*: read `t` (always the first key) and dispatch `om` to a dedicated channel
   **before** any market-data deserialization. A tick backlog can then never delay order state.
2. **Parsing in the webview.** Never `new WebSocket()` + `JSON.parse` in the UI. â†’ All ingest lives in
   the Rust core; the webview only ever receives coalesced 30â€“60 Hz delta frames over Tauri IPC.
3. **Subscription/rate discipline.** REST quotes are `~1 req/sec per instrument`; never poll. â†’
   All continuous data comes from the socket; Mongo answers historical/lookup questions (Â§7.9).

Net effect on the metrics that matter:

| Metric | Old terminal | New (WS + Rust) | Direction |
|---|---|---|---|
| Cold start | seconds (90.8 MB JSON parse) | <1 s (Mongo + in-process index) | **much better** |
| Tick â†’ pixel | ~16â€“300 ms (dispatcher + grid) | 16â€“33 ms (coalesced frame) | **much better** |
| Order submit â†’ ack | broker-dominated | broker-dominated | unchanged |
| CPU at 500 scrips | high, GC churn | low, no GC | **much better** |
| p99 order ack under tick burst | protected (separate socket) | **at risk** â†’ mitigated by fast path | designed |

### 7.7 Measurement plan (so the trade-off is falsifiable)

**Status: M1/M2/M5/M7 are implemented as `fv-cli` and run without credentials or market hours**
(`fv-cli bench`, `fv-cli replay`, `fv-cli doctor`). M3/M4/M6 need a live session.

| # | Test | Instrumentation | Pass criterion | Status |
|---|---|---|---|---|
| M1 | **Tick throughput** â€” 200 scrips, peak hours, 30 min | frames/s, bytes/s, parse Âµs p50/p99 | â‰¥ 3,000 frames/s sustained with <1 % dropped | harness âœ… / live â¬œ |
| M2 | **Tick â†’ delta frame** latency | monotonic timestamp at socket read vs emit | p99 < 50 ms | `Coalescer` tests âœ… / live â¬œ |
| M3 | **Order-ack latency under burst** | synthetic 5k-frame burst immediately before a test order | p99 ack â‰¤ baseline + 20 ms | â¬œ (needs live) |
| M4 | **Core CPU/RSS** | `tracing` counters + OS metrics | <10 % of one core, <150 MB RSS at 500 scrips | â¬œ (needs live) |
| M5 | **Cold start** | process start â†’ first rendered quote | <1 s | master load âœ… 2.7 s / render â¬œ |
| M6 | **Reconnect cost** | drop socket, measure data-restored time | <2 s to full quote set | â¬œ (needs live) |
| M7 | **JSON parse budget** | swap `serde_json` â†’ `simd-json`, compare | if gain <10 %, keep `serde_json` | baseline âœ… (4.43 Âµs/frame) |

**Measured baseline today (release, x86-64 Windows, local Mongo 4.4.2):**

| Metric | Value |
|---|---|
| classify only | 105,235,464 ops/s (0.01 Âµs/frame) |
| parse only | 266,451 ops/s (3.75 Âµs/frame) |
| parse + merge | 225,849 ops/s (4.43 Âµs/frame, 46.8 MB/s) |
| instrument master load | 182,901 docs in **2.69 s** |
| instrument search (`RELIANCE`) | 5 ranked hits, exact â†’ prefix |
| option chain (`NIFTY`, one expiry) | 550 legs, strike-ordered |

M7 verdict on this baseline: parsing is **2 % of one core at 5,000 frames/s**, so `simd-json` would
optimise something that is not the bottleneck. Do not add it before M1 shows a real ceiling.

### 7.8 Cross-platform design (Windows / macOS / Linux)

The product must run on all three. Everything below is a design constraint, not an afterthought.

**Rule: the core is platform-neutral.** `fv-core`, `fv-feed`, `fv-master`, `fv-store`, `fv-engine`,
`fv-market`, `fv-analytics` contain **zero** `cfg(windows)` / OS-specific code. Only the shell and
genuinely OS-bound integrations are conditional.

| Concern | Windows | macOS | Linux | Design decision |
|---|---|---|---|---|
| UI | WebView2 | WKWebView | WebKitGTK | Tauri picks per-OS; **no OS-native UI widgets** |
| Excel link (XLL/RTD) | âœ… | âŒ | âŒ | `#[cfg(windows)]` optional crate; excluded from default build |
| Secret storage | Credential Manager | Keychain | Secret Service | `keyring` crate abstracts all three |
| App data path | `%APPDATA%` | `~/Library/Application Support` | `$XDG_DATA_HOME` | `directories` crate; never hardcode |
| Fonts | Segoe UI | SF | varies (may lack a UI font) | **ship fonts**; no OS font assumptions |
| Tray / global hotkeys | Win32 | Cocoa | X11/Wayland | Tauri plugins; document Wayland limitations |
| Single instance | mutex | NSDistinct | lockfile | `tauri-plugin-single-instance` |
| Updater | Squirrel â†’ Tauri | `.app` bundle | AppImage/deb | `tauri-plugin-updater`; separate signing keys |
| Numeric formatting | ICU | ICU | ICU | fixed-format numbers in core; locale only for display |
| Time zones | â€” | â€” | â€” | **store UTC, render IST explicitly**; never rely on host TZ |
| Endianness | â€” | â€” | â€” | any on-disk binary format is **explicit little-endian** |
| Crypto/TLS | SChannel | Security.framework | OpenSSL/rustls | **`rustls` everywhere** for identical behaviour |
| MySQL/Mongo drivers | â€” | â€” | â€” | `mongodb` crate is pure Rust + rustls â†’ same on all OS |
| File watching / locks | â€” | â€” | â€” | `notify` crate; avoid OS-specific locking |

**Determinism requirements** (they prevent "works on my machine"):

- Money is `i64` **paise**, never `f64`. Prices cross the wire as strings (`"1287.30"`); convert once at
  the boundary. This also kills the old paisaâ†”rupee float-conversion bugs.
- Quantities are `i64`; lot sizes `i64`.
- All timestamps `chrono::DateTime<Utc>`; display layer formats IST.
- Sorting/ranking uses explicit comparators (no locale-collation dependence).
- No `usize` in persistent formats (32/64-bit differences).

**CI matrix:** `windows-latest`, `macos-latest`, `ubuntu-latest`, `cargo test --workspace`, plus
`cargo clippy -D warnings` and `cargo fmt --check`. Mongo-dependent tests are gated
(`FV_MONGO_URI`), so the suite passes without a database.

### 7.9 Local MongoDB as the cache of record

**[Observed]** on this machine (`mongodb://127.0.0.1:27017`, server **4.4.2**). The local instance
already holds the reference data that the old terminal re-parsed from a 90.8 MB file â€” so the new
core must **read from Mongo first and never re-query the broker for data it already has**.

#### Observed databases & collections

| DB | Collection | Docs | Role in the new app |
|---|---|---:|---|
| `STOCK` | `FINVASIA_SYMBOL` | 182,901 | **Primary symbol master** â€” Finvasia-native `EXCHANGE` + `token` (string) + `tradingSymbol`, `expiry`, `strikeType`, `strikePrice`, `underlying`, `lotSize` |
| `STOCK` | `INSTRUMENT` | 131,903 | Kite-shaped master (`instrument_token`, `tradingsymbol`, `instrument_type`, `segment`, `strike`, `lot_size`, `expiry`) â€” cross-reference / back-compat |
| `STOCK` | `INSTRUMENT_DETAIL_TYPE` | 557,610 | Segment/type detail (Java `InstrumentDetailType`) |
| `STOCK` | `SCRIP` | 2,923 | **Curated tradable universe** (`symbol`, `sector`, `hasDerivative`, `fragmentGroup`, `active`) |
| `STOCK` | `SNAPSHOT_INTRADAY` | 321,240 | Intraday OHLC/OI snapshots â€” historical answer source |
| `STOCK` | `DATA_STORED_TRACKER` | 87,061 | Backfill ledger (`underlying`, `instrument`, `dateUpdatedOn`, `foundInstrument`, `notFoundCount`) |
| `STOCK` | `EXPIRY_LOT_DETAILS` | 14 | `underlying` + `expiry` + `type` â†’ `lotSize` |
| `STOCK` | `HOLIDAY_LIST` | 123 | Trading holidays |
| `STOCK` | `ALERTS_MANAGEMENT` | 1,341 | Alert definitions |
| `STOCK` | `FV_ORDERS` | 0 | Target collection for the new app's order journal (currently unused) |
| `STOCK` | `CONFIGS_GLOBAL` | 30 | Global config |
| `STOCK` | `COMMAND_QUEUE` | 0 | Cross-process command channel (potential IPC to the app) |

Field-shape notes (important for correctness â€” the two masters differ in casing):

```
FINVASIA_SYMBOL  { Symbol, underlying, exchange, token:"158614", lotSize, tradingSymbol,
                   expiry:"2027-02-23", strikeType:"PE", strikePrice:1680 }
INSTRUMENT       { instrument_token:282257669, exchange_token:1102569, tradingsymbol:"BANKEX26NOVFUT",
                   name, last_price, tick_size, instrument_type:"FUT", segment:"BFO-FUT",
                   exchange:"BFO", strike, lot_size, expiry:ISODate, __v }
```

`exchange` + `token` is the join key to the WebSocket (`{"t":"t","k":"NFO|158614"}`).

#### Measured load (new core, release build)

`fv-cli master stats` against the live local database:

```
loaded 182,901 instruments in 2.69 s
underlyings     19,442
NSE 10,103 Â· BSE 12,950 Â· NFO 81,110 Â· BFO 47,597 Â· MCX 18,014 Â· CDS 13,124
NIFTY expiries  18 (2026-12-01 â€¦ 2031-06-24)
option chain    NIFTY 2026-12-01 â†’ 550 legs, strike-ordered
```

For comparison, the legacy terminal parses a **90.8 MB JSON file** on cold start before it can show a
single quote. 2.7 s is already a large improvement but is not the <1 s target: the remaining cost is
Mongo cursor iteration plus BSONâ†’struct mapping. Next step is `RawDocumentBuf` zero-copy reads, or a
cached binary snapshot refreshed from Mongo.

#### Index finding â€” dead indexes (worth fixing, it is free throughput)

**[Observed]** `INSTRUMENT` declares indexes on `tradingSymbol`, `dateStoredFor`, `candle`,
`kiteInstrumentToken`, `strikeType`, `strikePrice` â€” but its documents use `tradingsymbol`
(lowercase) and contain **none** of the other fields. Those indexes are idle storage and slow down
every insert/update. The same generic index set is duplicated across `FINVASIA_SYMBOL`,
`EXPIRY_LOT_DETAILS` and `DATA_STORED_TRACKER`.

Recommended before go-live (measured, reversible):

```js
// verify usage first
db.INSTRUMENT.aggregate([{ $indexStats: {} }])
// drop the ones with zero accesses, then create what the app actually queries
db.INSTRUMENT.createIndex({ exchange: 1, instrument_token: 1 }, { unique: true })
db.INSTRUMENT.createIndex({ exchange: 1, tradingsymbol: 1 })
db.FINVASIA_SYMBOL.createIndex({ exchange: 1, token: 1 }, { unique: true })
db.FINVASIA_SYMBOL.createIndex({ underlying: 1, expiry: 1, strikeType: 1, strikePrice: 1 })
```

#### Cache policy per data class

| Data class | Source of truth | Freshness rule | On miss / stale |
|---|---|---|---|
| Symbol master | Mongo (`FINVASIA_SYMBOL`) | per-exchange `UpdTime` stamp; refresh daily pre-market or on demand | call `GetInstrument`-style endpoint once, upsert, never per scrip |
| Intraday snapshots | Mongo (`SNAPSHOT_INTRADAY`) | append-only; `DATA_STORED_TRACKER` prevents re-fetch | fetch the missing window only |
| Live ticks / depth | **WS only â€” never cached as truth** | in-memory, coalesced | resubscribe |
| Orders / trades / positions | WS `t:"om"` for live; REST for reconciliation | reconcile on connect + every N min | REST, then journal to `FV_ORDERS` |
| Holdings / limits | REST | on login + on demand | REST |
| Holidays / lot sizes | Mongo | static | read once |

**Hard rule: no per-scrip REST calls.** The old app issued `Request sent for Get Scrips Info` per
strike (Â§6.4). The new app reads the master from Mongo; a scrip is only fetched when *genuinely absent*
and then written back.

#### Graceful degradation (required for mac/linux dev and CI)

`fv-store` exposes a `MasterStore` trait with three implementations:

1. `MongoMaster` â€” production.
2. `SqliteMaster` â€” embedded fallback so the app runs without a Mongo server.
3. `MemoryMaster` â€” tests.

Selection at startup: `FV_MONGO_URI` â†’ Mongo; else a local embedded snapshot; else a clear, actionable
error. **The app must never hard-crash because Mongo is down** â€” it degrades to "live feed only, no
history".

#### Server version risk

Local server is **4.4.2 (EOL, April 2024)**. The Rust driver (`mongodb` 3.x) works with 4.x, but 4.4
lacks newer features and receives no security fixes. Plan: test against 4.4.2 and 7.x; target 7.0 for
deployment. Keep the repository layer free of version-specific aggregation so both work.

---

## 8. Risk, security & compliance notes

| Item | Observation | Action |
|---|---|---|
| Transport | Session log shows `tcp://` (plaintext) for FEED/ORDER/REQUEST/TCHLINE on :5817/:5801/:5809/:5813. CozyMQ *supports* `ssl://` and exposes `ValidateServerCertificate` | New client uses `wss://` only; no plaintext order path (DR-1) |
| Credentials | Login uses user id + PIN/password + OTP/TOTP (`OTP_TOTP=True`). The **public API** documents OAuth 2.0, but this app deliberately **adopts the existing web session** instead of creating an OAuth session | Store tokens/secrets in OS keychain via `keyring`, never on disk in plaintext |
| Local plaintext | Session logs contain client ids, order ids, scrip and exchange messages | Encrypt or redact logs; cap retention (see Â§6.5) |
| Shared crypto constants | `CozyMQ` embeds a static key/IV-looking literal (`D2D6A3D98346956B22CA59795E4A181C`) and a license-SHA literal | Vendor-internal; **not** used by the new codebase (DR-1) |
| Licensing | Vendor is Kambala Solutions; redistribution of their DLLs is likely prohibited | Not applicable to the rewrite â€” official API only (DR-1) |
| Exchange compliance | SEBI Algo ID framework governs automated order flow; higher order rates require an approved algo ID | Complete SEBI algo registration before enabling automated/strategy order placement |
| Mongo server | Local instance is 4.4.2 (EOL); no security patches | Plan upgrade to 7.x; repository layer kept version-agnostic (Â§7.9) |
| Data retention | Session logs kept indefinitely (files from 2025-07 through 2026-11 present) | Define retention under your compliance policy |

---

## 9. Feature-parity checklist for the rewrite

Copy into your tracker; each row is one shippable slice.

```
[ ] P0  Login (user/PIN/OTP-TOTP), logout, session recovery
[ ] P0  Instrument master load + fast search (symbol/ISIN/company/near-symbol)
[ ] P0  Market watch: groups, add/remove/reorder, column chooser, save/restore
[ ] P0  Live ticks (LTP/chg/vol/OI), trend colours, sortable grid
[ ] P0  Snap quote with custom fields + compact mode
[ ] P0  Order entry: LMT/MKT/SL-L/SL-M, CNC/MIS/NRML/MTF, disclosed qty, remarks
[ ] P0  Order book (open/closed split) with all 29 fields
[ ] P0  Trade book, positions book, square-off
[ ] P0  Holdings + limits + margin used/available
[ ] P0  Settings: themes, fonts, title bar, order defaults, colours, notify
[ ] P0  Auto-update
[ ] P1  Depth 5/20, floating scrip view, spot rates, index watch/title bar
[ ] P1  Option chain with greeks + OI, der chain, implied vol
[ ] P1  Top-N movers, market/exchange status, exchange messages, UI messages
[ ] P1  AMO, CO/BO with trailing SL, trigger/GTT, basket, slicing, multi-leg
[ ] P1  Order history, product conversion + report, order/basket/span margin
[ ] P1  Alerts (day + GTT), position alerts, toasts/sound, notification centre
[ ] P1  Workspaces, shortcut manager, CSV export/import, diagnostics
[ ] P2  Desktop + web charts with indicator set, VWAP, pivots, scanners
[ ] P2  Payoff/greeks analytics, option & yield calculators
[ ] P2  Mutual funds, equity SIP
[ ] P2  Excel bridge (named pipe + optional XLL/RTD)
[ ] P3  Dealer/RMS/BLU/entity admin, plugin SDK, IVR, OFS/CNT/block
```

---

## 10. Open unknowns

| # | Unknown | How to resolve |
|---|---|---|
| U1 | Exact CozyMQ frame layout (length prefix, control-byte positions, LZ4 flag semantics) | pcap of one login/subscribe + differential replay |
| U2 | All 5,485 protobuf field numbers | metadata reader over `ProtoMemberAttribute` blobs; validate vs live frames |
| U3 | Whether production uses TLS on 5801/5809/5817/5813 | broker confirmation + pcap |
| U4 | Reconnect backoff / jitter parameters | runtime observation (strings show the path, not the constants) |
| U5 | Server-side subscription limits per role (30 observed for investor) | broker docs / role matrix |
| U6 | Which features are server-gated by `UserPrivilege` (`Investor`, `Dealer`, `Admin`) | login as each role |
| U7 | Actual CPU/GC profile of the current build | ETW/PerfView trace on a live session |

---

## 11. Appendix â€” key symbol index

| Symbol | File | Meaning |
|---|---|---|
| `CozyMQFramework.cozyMain` | `CozyMQ.dll` | bus client: `AddDevice`, `AddSubscription`, `SendRequest`, `PollSockets` |
| `CozyMQFramework.CozyDevice` | `CozyMQ.dll` | one socket: `ConnectDevice`, `Read`, `WriteToDevice`, `Reconnect` |
| `CozyMQFramework.CozyDeviceCallback` | `CozyMQ.dll` | callback maps: `AddSubSCBmap`, `AddReqSCBmap`, `Process` |
| `CozyApi.NorenConnection` | `CozyMQ.dll` | `CheckLicense`, `GetProfile`, `GetAddressMessage` |
| `CozyMQFramework.CozyConstants` | `CozyMQ.dll` | all protocol constants (`SUB`, `R SUB`, `fwd_all`, `LZ4`, â€¦) |
| `NorenApi.NorenApiMain` | `NorenApi.dll` | `CreateConnection`, `ConnectToBrokers`, `AddSubscription`, `SetHandOverRequest` |
| `NorenApi.NorenDeviceCb` | `NorenApi.dll` | reconnect + `ReconSubscriptions` / `ReconRegistration` |
| `NorenApi.FeedBroker` | `NorenApi.dll` | `SubscribeFor_MW_Update`, `SubscribeFor_IV_Updates`, auction/lagged feeds |
| `NorenApi.TouchLineBroker` | `NorenApi.dll` | `SubscribeFor_DEPTH_Update` |
| `NorenApi.OrderBroker` | `NorenApi.dll` | `PlaceNewOrder`, `CancelOrder`, `SendReqToModifyOrder`, `SendAutoSquareOff` |
| `NorenApi.ReqBroker` | `NorenApi.dll` | all request/response RPCs (login, limits, positions, masters, admin) |
| `NorenApi.UFT_Convertor` | `NorenApi.dll` | `ProtoSerialize` / `ProtoDeSerializer`, price & time conversion |
| `NorenApi.PriceConvertor` | `NorenApi.dll` | paisaâ†”rupee, price formatting by precision |
| `NorenPlugin.ApiUtils` | `NorenPlugin.dll` | `ProtoSerialize`, `ProtoDeSerializer` |
| `UFTrader.UFT_Stores.MarketWatchStore` | `Finvasia.exe` | group + scrip watch state, save/restore, subscription updates |
| `UFTrader.UFT_Stores.MTObservableCollection<T>` | `Finvasia.exe` | thread-safe observable collection used by every grid |
| `UFTrader.UFT_Stores.SequencingService` | `Finvasia.exe` | orders collection-change delivery |
| `UFTrader.ScripsDb` | `Finvasia.exe` | in-memory instrument DB + all search/option-chain queries |
| `UFTrader.SqlLiteDb` | `Finvasia.exe` | thin SQLite wrapper |
| `UFTrader.UFTConfig` / `SettingsStore` | `Finvasia.exe` | config + per-grid preference persistence |
| `UFTrader.PerfMonitor` | `Finvasia.exe` | `Start`/`Stop` timing probes |
| `Finvasia.exe` app settings | `Finvasia.exe.config` | endpoints, key, chart endpoints, CO/BO trail, 2FA label |

---

## 12. Decision record

**DR-1 â€” Transport: official Shoonya API, not the CozyMQ bus.** *(Accepted)*

- **Context.** The shipped terminal speaks a proprietary protobuf/CozyMQ bus (6 sockets, device
  identity + licence handshake). Re-implementing it requires bypassing an access control and
  reimplementing undocumented framing, plus a vendor-licence question.
- **Decision.** Build on the documented Shoonya REST + WebSocket API (`api.shoonya.com`).
- **Consequences.** Wire is somewhat slower (Â§7.6) and order-ack isolation must be engineered
  (Â§7.6 risk 1). In exchange: no schema recovery, TLS by default, a supported contract, and
  ~6 months of Phase-0 work removed.
- **Reversal cost.** Low for the UI/engine; the `fv-feed` transport is behind a trait, so a vendor
  CozyMQ integration could be added later without touching the core.

**DR-2 â€” Local MongoDB is the cache of record for non-live data.** *(Accepted)*

- Already-populated locally (`INSTRUMENT` 131,903 / `FINVASIA_SYMBOL` 182,901 / `SNAPSHOT_INTRADAY`
  321,240). Eliminates the 90.8 MB startup parse and per-scrip server queries.
- Live feed is **never** sourced from Mongo; Mongo supplies history, masters and reference data only.
- Requires degrading gracefully when Mongo is unavailable (Â§7.9).

**DR-3 â€” Cross-platform from day one.** *(Accepted)*

- Windows, macOS, Linux. Platform-neutral core; OS-bound features (Excel XLL) isolated behind
  `cfg(windows)`. Deterministic money (i64 paise), UTC timestamps, explicit LE on-disk formats.

**DR-4 â€” Ingest never runs in the webview.** *(Accepted)*

- Socket + JSON parse + state live in Rust; the webview receives coalesced delta frames only.

---

## 13. Implementation status

Phase 0/1 is implemented and verified ([`README.md`](README.md), [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)).

| Crate | Scope | Tests |
|---|---|---|
| `fv-core` | `Price` (i64, 6 dp), `SymbolKey`, `Quote` | 17 |
| `fv-feed` | frame decode, `QuoteBook` diff-merge, subscription batching, replay, legacy WS transport + heartbeat + scope fallback + live subscribe commands | 42 |
| `fv-master` | `MemoryMaster` index/search/option-chain, Mongo loader (both collection shapes), multi-term search | 18 |
| `fv-store` | memory + Mongo backends, tracker freshness rule, snapshot upsert, order journal | 16 |
| `fv-engine` | `Coalescer` (bounded, deterministic), `TokenBucket` (venue limits) | 12 |
| `fv-bridge` | `MarketData` state, watch/chain diffing, subscription budget, DTO formatting | 21 |
| `fv-cli` | build-date calendar + CLI contract as a real process | 8 |
| `ui/` | formatting + `QuoteTable` merge/prune/placeholder (vitest) | 14 |
| **Total** | | **165** |

Gates: 134 core Rust + 17 desktop Rust + 14 UI = 165, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo fmt --check`, `svelte-check` (0 errors/warnings).
Shipped via `scripts/release.ps1` into `releases/` as a desktop app plus a CLI.

### Phase 2a â€” desktop UI (implemented)

`fv-bridge` + `src-tauri` + `ui/` add a Tauri 2 window over the same engine:

| Piece | Behaviour |
|---|---|
| Market watch | coalesced deltas, trend colouring, placeholder row immediately on add |
| Snap quote | merged quote + instrument metadata, read-only (order entry is Phase 2b) |
| Instruments | debounced master search (Mongo, else bundled sample) and watch add/remove |
| Stocks | list or 3-column draggable group cards; card search adds stocks/options/futures/indices |
| Diagnostics | backend, frame rate, decode errors and the live connect control (no demo switch) |
| Status bar | source, backend, instrument count, watch budget, frames/s, build |

Threading: one producer â†’ one consumer that owns the state lock â†’ 60 Hz delta events. The lock is
never held across an `.await`, `stop_feed` aborts the producer, and the frontend releases every
listener on teardown.

Two defects were caught by the new tests:

1. **`c` was never mapped to `prev_close`**, so change/trend would have rendered blank for every
   instrument. The venue's `c` is the reference close; it now populates both.
2. **A watched instrument had no row until its first tick**, so adding an illiquid scrip looked like
   a no-op. `QuoteTable` now inserts a placeholder row immediately.

One defect was caught by measuring the running app rather than by a test:

3. **Replay pacing was capped at ~64 Hz on Windows.** A per-frame `sleep(1/hz)` interacts badly with
   the ~15.6 ms timer granularity: a 120 Hz demo measured 65/s. Pacing now measures real elapsed time
   and replenishes a frame budget, which holds 120/s (verified 119â€“122/s) and will replay a
   high-rate real capture at its true speed.

End-to-end verification of the shipped app (`FV_AUTOSTART_DEMO=1`, debug log): window opens,
182,901 instruments load from Mongo, 3 capture symbols enter the watch, frame counter climbs
~120/s with 0 decode errors.

A fourth defect was reported from actually launching the released build:

4. **The desktop window showed `ERR_CONNECTION_REFUSED` for `localhost:5173`.** Cause:
   `tauri-build` marks a build as *dev* unless the `tauri` crate is compiled with `custom-protocol`;
   a plain `cargo build --release` therefore loads `devUrl` instead of the embedded frontend. The
   process, backend and master load all worked, which is why the earlier smoke test passed â€” it
   verified the Rust side but not that the webview rendered. Fixed by building through
   `npm run tauri:build`, and `scripts/release.ps1` now probes port 5173 during release and fails if
   the shipped app reaches for the dev server.

### Phase 2b â€” live data (implemented)

Reported symptom: *"start demo feed doesn't do anything"*. Two independent causes, both found by
attaching to the running WebView2 over the DevTools protocol rather than guessing:

5. **No Tauri capability file**, so `plugin:event|listen` was denied by the ACL
   (`Command plugin:event|listen not allowed by ACL`). Every `listen()` failed, the init routine
   aborted before hydrating, and the grid stayed empty. Added
   `src-tauri/capabilities/default.json` with `core:default`, and made listener registration
   per-listener so one failure can no longer blank the app.

6. **The live protocol was the wrong generation.** The documented OAuth flow
   (`wss://â€¦/NorenWSAPI/`, `t:"a"` + `accesstoken`) does not accept the sessions this account holds.
   The working protocol â€” confirmed live â€” is the legacy one:
   `wss://api.shoonya.com/NorenWSTP/`, frame `{"t":"c","uid","actid","susertoken","source":"WEB"}`,
   ack `{"t":"ck","s":"OK"}`, heartbeat `{"t":"h"}` every 3 s. Web-minted tokens require
   `source:"WEB"`; the client falls back to `"API"` on `NOT_OK`.
   Also: `NorenWClientTP` (used by the older in-house client) now returns **502**; the live REST base
   is `NorenWClientAPI`.

7. **`report_schoonya` in `fv-cred.json` is a password, not an account id.** Using it as `actid`
   made the handshake fail silently. `actid` now defaults to the user id.

8. **The venue serves one websocket per token.** A pre-flight probe connection left the real
   connection silent. The probe was removed; connection state is reported from the single session via
   `FeedState`, so the UI shows *connected* only after the handshake actually succeeds.

Verified end-to-end through the UI: session adopted from `CONFIGS_GLOBAL` (issued 2026-11-26),
`live feed connected source=WEB`, NTPC 321.80 â†’ 321.70 with bid/ask and volume, ACC 1262.80,
182,901 instruments loaded.

Notable defects found and fixed during implementation â€” each is a class of bug the legacy code had:

1. **Malformed JSON silently became an "unknown frame".** Now validated with `IgnoredAny`, so
   corruption is an error while a genuinely new frame type stays observable.
2. **Mongo driver panicked at runtime teardown** (background pool outliving tokio). Fixed with an
   explicit `Store::shutdown()` / `Client::shutdown()` on every path. This is the resource-hygiene
   rule from Â§6.5 applied to the new stack.
3. **Backoff cap ignored jitter** (60 s Ã— 1.2 = 72 s). Base now capped at 50 s with a hard 60 s clamp,
   and the jitter band is asserted by a test.
4. **`Quote` derived `Default`**, which would have allowed a quote with an empty `SymbolKey`. Removed;
   construction goes through `Quote::empty(key)` so the invariant cannot be violated.

Completed in later phases. **No OAuth session is created by this app.** It adopts the web-scoped
session already persisted in MongoDB; the public-API OAuth handshake is not used.

---

### Phase 2c - relaxed search + live subscription (implemented)

Two usability gaps reported after using the app:

9. **Search was a single substring match**, so `"nifty 25800"` found nothing. It is now multi-term
   with AND semantics: every term must match a symbol prefix, underlying prefix, symbol/name
   substring, or a strike price (strike compared as integer strings - no float arithmetic).
   `"nifty 25800"` and `"25800 nifty"` return the same contracts. Verified against the live master:
   6 NIFTY 25800 CE/PE legs across expiries; `"nifty 99999"` correctly returns nothing.

10. **Adding an instrument did not subscribe it.** The watch change only updated the UI; the socket
    subscribed once at connect. `fv-feed` now exposes `FeedCommand::{Subscribe, Unsubscribe,
    Shutdown}` on a channel the session selects on, so a watch change is applied to the open socket
    and the full set is re-sent after any reconnect. Verified live: adding
    `NIFTY01DEC26C25800` logged `subscribed while live count=1` and the row began ticking
    (245.65 -> 245.30 with bid/ask and volume) on the *same* connection - no reconnect.

---

### Phase 2d - option chain, with a hard subscription budget (implemented)

The legacy screenshot shows ~10 windows. Only the option chain is implemented so far; the trading
books need the REST scope decision (see below).

11. **Option chain**: full expiry browsable from the local master (550 NIFTY legs), but only a
    **window around the money** is subscribed (default ±10 strikes = 42 legs). The UI shows
    `N legs / M live` so the difference is obvious, and nothing is subscribed until the user presses
    *Load and subscribe*.

12. **A 550-leg chain polluted the market watch.** `QuoteTable.upsert` appended unknown delta keys,
    so every chain leg appeared in the watch grid and was labelled "watching". Deltas now update only
    rows that are already on the watch list.

13. **Per-broker subscription budgets** (default 100 each). Shoonya and Kite are counted
    independently; both are configurable in Settings and stored in `broker-settings.json`. The
    priority when a budget is tight is watch → positions → Stocks groups → Index groups → chains.
    Overflow is returned in the plan and surfaced in the UI. `status.subscribed_*` /
    `status.limit_*` expose the per-broker counters, and the status bar renders
    `subscribed N/total` plus `s N/limit` and `k N/limit`.

Verified with one connection: 550-leg chain browsable, **42 subscribed**, per-broker counters visible,
bid/qty/LTP/ask/qty/change/%/volume all populated, and every chain row showing *Add* rather than
"watching".

---

### Phase 2e - account views, groups, index watch, auto-connect (implemented)

14. **Read-only account screens.** `Positions` (funds chips + position rows + exact fixed-point
    totals) and `Order book` (pending/closed) poll on demand only. They use the **web REST base**
    because the persisted token is web-scoped: `NorenWClientAPI` answers 401 for `Limits` /
    `PositionBook`, while `NorenWClientWeb` answers 200. The client tries the preferred base and
    falls back once on a session error, then remembers which worked. No orders are placed or modified.

15. **Groups** are named watch lists persisted locally (`watch-groups.json`); loading one replaces the
    watch list and re-subscribes within the budget. No broker calls.

16. **Index watch** lists index instruments from the local master with Add/watch; **Spot rates** is a
    strip on the market page built from watched indices (`is_index` on the quote DTO), so it costs
    zero extra subscriptions.

17. **Auto-connect on launch.** The watch list is persisted (`watch.json`) and, when a stored/env
    token still validates, the feed starts without a click. If it does not validate, the current
    build performs the fv-client `QuickAuth` TOTP login and persists the new token; the original
    implementation only adopted existing sessions. Verified:
    `auto-connecting with an existing session keys=2` followed by `live feed connected source=WEB`.

---

### Phase 2f - workspace layout (implemented)

The first layout pass replaces the sidebar shell with the structure the operator sketched:

- **Account strip**: `Account details` (user, account, profile, login state, stored-session age,
  position count), `Funds available` (cash, blocked, turnover), `RPNL` (realised, summed from
  `rpnl`), `MTM` (unrealised, summed from `urmtom`). One `account_summary` call feeds all four and
  only runs on mount, on first connect, or on manual refresh - never on a timer.
- **Tabs**: `Index`, `Option chain`, `Instruments`. Market watch and the account screens moved to a
  `More` menu.
- `indices_list` needed a token allowlist because `FINVASIA_SYMBOL` tags indices as `strikeType: "EQ"`
  with no segment; NSE index tokens 26000/26009/26013/26017/26037/26074 are verified against the
  local master.
- Two data defects fixed during the pass: `pendordvallmt` arrives as a sentinel (999999999999.00)
  and is no longer shown, and the Index page raced the master load (it stayed empty because the
  first refresh returned nothing and never retried).

---

### Phase 2g - row actions and option-chain hand-off (implemented)

- **Right-click anywhere a row appears** (`Index`, `Instruments`, `Market watch`) opens a context
  menu. The first item is `Open option chain (UNDERLYING)` and is enabled only when
  `MemoryMaster::has_derivatives` finds at least one option or future leg for that underlying
  (`fno_underlyings`, case-insensitive). No broker call happens to decide this: it is answered from
  the local master.
- Choosing it hands `{underlying, nonce}` to `OptionChain`, which switches tab, sets the underlying,
  loads the nearest expiry and applies the existing +/- strike subscription window. The chain is
  still only subscribed on an explicit request, so the per-broker budgets are untouched until then.
- Two root causes fixed along the way:
  - Rows restored from `watch.json` were created **before** the master finished loading and stayed
    bare placeholders (no `underlying`, `has_fno: false`). The app now re-hydrates on `master:ready`.
  - `watch_quotes` only returned keys present in the quote book, so a watched instrument with no
    tick yet produced no row metadata at all. It now falls back to `placeholder_dto`, which carries
    the symbol, underlying, index flag and F&O flag with no prices.
- Verified against the built app with auto-connect disabled (no broker contact): right-clicking the
  NIFTY index row showed `Open option chain (NIFTY)`, switched to the Option chain tab with `NIFTY`
  selected, and loaded 550 legs with 42 subscribed.

### Phase 2h - Stocks tab (implemented)

The tab after Index lists the NSE cash-equity universe, all from the local master:

- Detection is `is_cash_equity`: NSE, not an index/option/future, and either
  `segment = "NSE-EQ"` (Kite shape) or a `-EQ` series suffix (`FINVASIA_SYMBOL`). Bonds such as
  `0ABCL30-N0` and the other NSE series are excluded. Current universe: **2,786 symbols**, including
  ETFs, which the venue itself lists in the cash EQ segment.
- Watched symbols are pinned to the top (watch-list order), the rest alphabetical. Adding or removing
  a watch re-sorts immediately; no broker call is involved.
- The table is virtualised (only ~20 rows in the DOM regardless of universe size), with symbol/name
  filtering and the shared right-click menu (open chain when F&O exists, add/remove watch).
- Quotes only exist for watched rows; everything else shows metadata and dashes.
- Verified with the bundled replay: NTPC and ACC moved to the top with live LTP/change/volume while
  the remaining 2,784 rows stayed alphabetical.

### Phase 2i - option-chain quad layout (implemented)

The chain grid is now the standard calls/strike/puts ladder:

- **Calls left, puts right, strike in the middle.** Both sides are mirrored: OI, d OI, volume, LTP,
  change, bid qty, bid, ask, ask qty (the bid/ask pair sits next to the strike on both sides).
- **Default window:** 10 strikes either side of the ATM (21 rows), controlled by *Far strikes*. The
  backend still subscribes only `strikes*2+1` strikes (42 legs at the default), so the per-broker
  budget is untouched.
- **Budget clamp:** pinned chains share the per-broker budgets. When a newly loaded chain cannot
  fit its whole window, the backend keeps the **ATM-nearest** legs first (not the lowest strikes) and
  emits `chain:warning` with the accepted/total count, so a partial chain is explained instead of
  looking like a feed failure.
- **ATM/spot:** the chain asks the local watch quotes for the underlying spot and passes it to
  `chain_load`, so the window centres on the market rather than the middle of the chain. The ATM is
  frozen at load so ticks do not shift the ladder under the cursor. If the underlying is not watched
  (and no ATM is typed), the middle strike is used.
- **Moneyness:** CE ITM below the reference, PE ITM above it; ATM row and strike cell are highlighted.
- **Size fills:** OI and volume cells carry a proportional background bar, mirrored (calls fill toward
  the strike from the right, puts from the left). Same scale across both sides.
- **d OI:** `oi - poi` from the venue's own previous-OI field, coloured green/red. IV is intentionally
  absent because the WS frames we receive do not carry it.
- Verified against a 43-frame synthetic NIFTY replay (NSE|26000 spot + 42 legs), no broker contact:
  spot 25,884.50, ATM 25,900.00, 42 live, 21 strikes, fills and d OI populated.

### Phase 2j - probe safety (implemented)

`FV_NO_AUTOCONNECT=1` now also short-circuits `account_summary`, so screenshots and the release
dev-URL probe cannot make REST calls even when a stored session exists. Previously the header cards
refreshed and hit `Limits`/`PositionBook` on every probe run. `positions_load`, `orders_load` and
`place_order` use the same offline guard.

---

### Phase 2k - watched stocks and containers (implemented)

- The Stocks tab no longer loads the full universe. It shows **only the stocks in the active
  container** (`stocks_watched`); the rest are reached through the search flyout (`stocks_search`,
  restricted to NSE cash equities).
- Containers are the existing named watch lists with an `active` pointer. A default `Watchlist` is
  created from the persisted watch list at startup. Create (copies the current watch), delete,
  switch and inline rename (double-click) are supported. Every `watch_add`/`watch_remove` writes the
  live list back into the active container, so the sidebar count and watch list cannot drift.
- Switching a container replaces the watch list and re-subscribes within the per-broker budgets;
  the file work is local and broker-free.
- Search is debounced and ignores stale responses; the flyout marks already-watched rows and adds
  directly to the active container.

### Phase 2l - resizable bottom dock (implemented)

- Positions and the order book moved out of the More menu into a bottom dock. They sit side by side
  with a draggable vertical divider; the whole dock resizes by dragging its top edge and persists
  height/split/open state in `localStorage`.
- The dock is **collapsed by default**, and the books mount only when it is opened. Positions and
  orders therefore make no REST calls until explicitly opened; each panel has manual refresh.
- `positions_load`/`orders_load` return empty results under `FV_NO_AUTOCONNECT=1`, keeping
  screenshots and release probes broker-free. The order book refreshes on the `orders:changed`
  event after a confirmed placement.

### Phase 2m - prepared order tickets (implemented)

- Each option row exposes a trade column on both sides; **B/S appear on row hover** (low opacity
  otherwise). They open a ticket; nothing is sent until **Confirm**.
- Defaults are global and persisted in `order-defaults.json`: lots, product (`I`/`C`/`M`), validity
  (`DAY`/`IOC`). Shoonya rejects `MKT`, so the ticket and defaults expose **LMT only** and price is
  mandatory. Buy defaults to the current ask, sell to the current bid (LTP fallback).
- The backend validates the instrument/key, lot size, side, product, price and quantity before any
  wire call, uses `ordersource: "API"`, and tags each order with a unique `remarks` for
  reconciliation. `jData` is form-encoded on the write path because symbols such as `M&M` contain
  `&`; the read path keeps its proven raw body.
- **Source guard:** orders are accepted only when the feed source is `Live`. Replay/idle tickets can
  be reviewed but Confirm is disabled, and the backend rejects them. `FV_NO_AUTOCONNECT=1` rejects
  every order. A 401 may retry once on the other REST host; network failures are never retried, so
  an ambiguous send cannot be duplicated.
- No real order is sent by the test suite; payload building, LMT enforcement, response parsing,
  defaults persistence and form encoding are unit-tested, and the UI was exercised with a
  broker-free synthetic replay (ticket opens, Confirm disabled, no order).

### Phase 2n - order status and global F1/F2 (implemented)

- The order book classified `CANCELED` (single L) as pending because the old set only knew
  `CANCELLED`. `isClosedOrder()` now normalizes case/spacing and accepts both spellings plus
  `COMPLETE`, `COMPLETED`, `REJECTED`, `LAPSED` and `EXPIRED`. Unit-tested.
- `order_target` resolves any instrument key into exchange, trading symbol, lot size, expiry/strike,
  index flag, `tradeable` and its current quote. Stock, futures and option rows now feed the same
  generic ticket.
- **F1 buys, F2 sells** the last hovered row/leg. Stocks, Instruments, Market watch and the chain
  publish the hovered key; the tabs bar shows the active target. Indices return `tradeable: false`.
- The ticket became global (App-level), so defaults live in one place and every screen uses the same
  confirm flow. Replay/offline and non-live sources still disable Confirm; the backend also rejects
  a non-live or non-tradeable request.

### Phase 2o - groups, colours and themes (implemented)

- "Containers" are presented as **Groups** in the UI. Creating a group copies the current watch,
  switching loads it, and add/remove writes back to the active group.
- Each group persists a `#RRGGBB` colour in `watch-groups.json`; the Stocks sidebar shows a colour
  chip that opens the system picker. Colours follow group rename/delete.
- **Appearance** offers Midnight, Graphite, Ocean, Contrast, Light, Nord, Solarized, Tokyo Night,
  Forest, Plum and Sand themes plus six accent presets and a custom accent. Theme and accent are
  applied before mount (`main.ts`), applied live on every picker click, and stored locally.
  CSS colour variables cover the account strip, tabs, chain bands, strike/ATM cells, modals and
  banners, so the Light theme is not just an inverted background.

### Phase 2p - compact header, group cards and theme polish (implemented)

- **Account header collapses** to a 34 px single band (feed state, account, cash, RPNL, MTM and
  position count) with a chevron. The choice is persisted in `fv.headerCollapsed`.
- **Demo/Stop controls were removed from the UI** (More menu, Market Watch empty state and
  Diagnostics). The replay backend remains for the CLI and `FV_AUTOSTART_DEMO=1` smoke tests, but a
  normal user only connects the live session.
- **Theme changes apply immediately.** The picker no longer has an Apply step; every theme or accent
  click rewrites `data-theme`/accent variables and localStorage at once. Six themes were added
  (Nord, Solarized, Tokyo Night, Forest, Plum, Sand).
- **Stocks -> Cards** is a second layout: three-column group cards in an endlessly scrolling grid.
  Cards drag to reorder (order persisted in `watch-groups.json`), collapse independently
  (localStorage), and show mixed instrument kinds with live quotes. All group members are subscribed
  (`set_group_keys`), so every card streams even when its group is not the active list.
- Each card's **+** opens a full-master search (stocks, futures, indices and **options**) and adds
  the chosen key to that group (`container_add`). Removing (`container_remove`) and reordering
  (`container_reorder`) are group-scoped; when the edited group is active the watch list is
  reconciled too. The union of every group, the active watch and the option chain stays within the
  per-broker budgets; excess keys are reported.
- Pure ordering/label helpers live in `ui/src/lib/features/stocks/cards.ts`; preference parsing lives
  in `ui/src/lib/layoutPrefs.ts`. Both are unit-tested. Rust tests cover group add/remove/reorder,
  order persistence across rename and the mixed card row builder.

---

### Phase 2q - group editing, sorting, margin and extended orders (implemented)

- **Cards** now support inline rename (double-click) that keeps the card in its current slot, an
  **x** delete action, a **New card** tile that creates an empty group without stealing the active
  watch list, and both layouts share a **Sort** selector: Name,
  Price (high first), Added and Custom. Custom order is stored per group in `watch-groups.json`;
  dragging rows inside a card while Custom is selected updates it. The list layout applies the same
  custom order to its visible cash-equity rows.
- **Option-chain right-click** on a CE/PE cell opens a context menu with a left-hand child submenu
  listing existing Stocks cards plus an inline new-card input. It uses `container_add` and, when
  needed, `container_create_empty`; active-group edits also reconcile the live watch set. No modal is
  involved.
- The top account strip now formats cash, blocked, turnover, RPNL and MTM with Indian digit grouping
  and derives colour from the parsed value, so `"1,23,456.70"` no longer falls back to a flat colour.
- **Ticket price is the LTP snapshot** captured when the dialog opened (no ask/bid drift). The ticket
  also shows broker pre-trade margin from `GetBasketMargin`, debounced as size/price/type change.
- **Order types:** LMT, MKT (protected), SL-L and TSL. Shoonya rejects raw MKT/SL-M on the API, so
  MKT sends a marketable LMT at LTP + 1% (minimum one tick); SL-L/TSL send `trgprc`. Every generated
  price is snapped to the instrument tick (buys up, sells down for protected market; nearest for
  explicit limits/triggers), using the master tick with a venue fallback (0.05 F&amp;O/MCX, 0.01 cash,
  0.0001 CDS). TSL registers an
  in-memory trailing monitor that calls `ModifyOrder` as LTP moves favourably, and drops itself on a
  modify failure. Trailing stops run only while the app is live.
- **Square off:** right-click a live position to send the opposite side for the absolute net quantity
  with the same protected market order. Any trailing monitor for that key is removed. The command
  refreshes the session on demand, falls back to the position LTP from the table if the socket has not
  ticked yet, and maps a stale CNC product to NRML on derivatives instead of letting the broker reject
  it.
- Tests: pure UI request building, Indian formatting, sorting/custom fallback, layout preferences;
  Rust payload/margin/modify builders, protected market conversion, defaults, custom order and empty
  group creation.

### Phase 2r - startup resilience and live group cards (implemented)

- Removed the duplicated Diagnostics banner; only the workspace-level notice is rendered.
- Empty installs seed **NIFTY 50** (`NSE|26000`) into the active group so the watch list is never
  empty and auto-connect always has a subscription.
- Startup adopts a valid stored token; if it does not validate, it runs the fv-client's TOTP
  `QuickAuth` flow and writes `FINVASIA_LOGIN_DETAIL` / `FINVASIA_LOGIN_DATE` back to
  `CONFIGS_GLOBAL`. Login failures are emitted as `feed:error` and shown in the UI.
- Gateway/transport drops are reported as `feed:error`; `run_forever` reconnects with backoff and a
  successful connection clears the banner.
- All group members are subscribed through `set_group_keys`, so every Stocks card streams live, not
  just the active group. The union with the active watch and option chain stays within the 100
  instrument budget.

### Phase 2s - workspace tabs, card controls and release stamp (implemented)

- Tabs are now **Index**, **Stocks**, dynamic **Option chain** tabs and **Settings**, all visible
  with icons and intent colours. Pinned chains are top-level tabs; the secondary chain tab bar was
  removed. The hidden More menu and Groups tab were also removed; Order defaults, Appearance and
  Diagnostics live inside Settings.
- Tab corners use a solid 6 px radius instead of pills, and the F1/F2 hint no longer sits between
  tabs.
- The account-strip collapse/expand control is a single larger right-hand chevron in both states.
- Market Watch renders the union of the active watch list and all group members; its x removes the
  instrument everywhere, while a card's x removes only from that card.
- Every card has an always-visible search box, a per-card sort selector, and larger add/toggle
  icons. Per-card sort choices are stored in `fv.groupSort`.
- Option-chain F1/F2 arming is side-aware: hovering or clicking a call cell arms that CE, and a put
  cell arms that PE, instead of the row always selecting its call leg.
- The redundant Option-chain panel header was removed; leg/live badges moved into the compact
  control row, and the Spot/ATM/Expiry summary uses a shorter strip to recover vertical space.
- `release.ps1` now sets `SOURCE_DATE_EPOCH` before building, so the binary and artifact tag use the
  current day instead of a stale compile date.

### Phase 2t - pinned option-chain tabs and order wire fix (implemented)

- A loaded option chain exposes **Pin**. Pinning keeps that chain mounted as its own top-level tab,
  keeps focus on it, and maintains exactly one spare blank Option-chain tab for the next underlying.
  Pinned tabs stay subscribed across workspace switches; closing a tab releases its legs.
- `MarketData` now keeps a `BTreeMap<chainId, keys>` so several chains can be subscribed at once.
  `chain_load`/`chain_close` are chain-tab scoped; the chain union participates in the same 100
  instrument budget as the watch list and groups.
- Fixed live order submission: `jData` is sent as raw JSON with only embedded `&` escaped. Fully
  percent-encoding the JSON was rejected by the venue as `jData is not valid json object`.
- Tests cover independent pinned-chain subscriptions and the raw-JSON/`&`-escaping wire body.

### Phase 2u - live positions, account totals and order updates (implemented)

- `positions_load` subscribes the position-book instruments through `set_position_keys`, so the
  websocket carries their LTPs. The position table recomputes LTP, MTM and total P&L on each quote
  and leaves the REST realised P&L untouched (no compounding).
- The account strip reuses those live totals, so RPNL/MTM move with the market instead of waiting
  for another REST summary.
- `om` order frames now emit `orders:changed`; the order book and positions refresh from that event.
- Terminal order changes raise a fixed toast: fills (quantity + average), rejections (broker reason),
  cancels/lapses (amber). Historical orders are seeded on launch so old rejections are not replayed.
- The order write body was also fixed: `jData` stays raw JSON with only `&` escaped, avoiding the
  venue's `jData is not valid json object` rejection.

### Phase 2v - instrument-aware products and chain tab focus (implemented)

- Option/futures tickets no longer offer **C - CNC**. They expose **M - NRML (carry forward)** and
  **I - MIS (intraday)**; a saved CNC default is normalised to NRML for derivatives. Cash equities
  keep CNC/MIS. The backend also rejects CNC on NFO/BFO/CDS/MCX with an actionable message.
- Pinning now keeps exactly one spare blank chain tab and leaves focus on the pinned chain; duplicate
  blank tabs created by repeated pinning are normalised away.
- Chain field ids are unique per tab, so labels and programmatic focus cannot jump to a hidden chain.
- Square-off is hardened: it refreshes the session (`ensure_session`), accepts the position LTP as a
  price fallback when no websocket tick exists, validates a non-zero quantity, and normalises CNC to
  NRML on derivatives. Success and failure both raise the global order toast.
- Protected market prices and all order prices are aligned to the exchange tick. A sell rounds down and
  a buy rounds up so the order stays marketable; this fixes
  `ORA:Price 73.16 is not a multiple of tick size 0.05`.
- Broker REST traffic is logged at DEBUG to
  `%APPDATA%\com.hfinvasia.desktop\logs\broker.<date>.log` (daily rotation, 7 files): route, host,
  redacted `jData`, HTTP status, elapsed time and redacted response. Tokens, passwords, TOTP and
  `jKey` are replaced with `***`. Websocket order frames log order number, status and symbol. Set
  `RUST_LOG=info` to quieten it; the default verbose desktop-crate logging is temporary until order
  flow is verified.

### Phase 2w - unified instrument menu, index workspace and resizable books (implemented)

- Every instrument row (Index, Stocks list, Stocks cards, instrument search, option chain) now
  right-clicks into one menu: **F1 - Buy**, **F2 - Sell** when tradeable, **Option Chain**
  when F&O exists, then row-specific actions (`Remove`, `Add`, or `Add to card`). A non-tradeable
  index shows an explicit "not tradeable" item instead of a broken action.
- The **Market watch** tab was removed; it duplicated the Stocks list/cards and had no unique
  action. The Stocks list and card views keep the full-master search and add/remove flow.
- `order_target` now carries `underlying` and `has_fno`, so the menu is driven by the instrument
  master rather than per-tab guesses.
- The **Index** tab now matches Stocks: List/Cards toggle, group selector, filter, add-index search,
  sort, and the same group-card actions (rename/delete/create/drag/sort/collapse/add/remove).
- Positions and order-book tables have draggable column widths and a right-click header menu to
  show/hide columns or reset. Widths and visibility persist in `localStorage`.
- Group-card add/collapse/delete and row-remove icons are SVG, aligned in fixed-size buttons, with
  bolder labels. The bottom dock bar uses the same SVG chevron and no longer clips its content.
- Added the Visual Studio Code theme family: Abyss, Dark (Visual Studio), Dark 2026, Dark High
  Contrast, Dark Modern, Dark+, Kimbie Dark, Light (Visual Studio), Light 2026, Light High Contrast,
  Light Modern, Light+, Monokai, Monokai Dimmed, Quiet Light, Red, Solarized Dark, Solarized Light and
  Tomorrow Night Blue. The catalogue is now 30 themes.
- Index and Stocks share one List/Cards preference, so the Index container always matches the Stocks
  view. The account-strip collapse control now uses the same SVG chevron as the dock.
- Index groups are independent: they live in `index-groups.json` and have their own active pointer, so
  deleting or renaming a Stocks group never changes the Index tab. The first run seeds an **Indices**
  card from the master. Both group sets share the per-broker subscription budgets.
- Every scroll surface (Settings, list/card panes, order book, dialogs) uses `overscroll-behavior:
  contain` and a proper flex scroll container, so trackpad/wheel scrolling works consistently.
- Escape closes any dialog from inside its body, including the order ticket with focus in the
  quantity field.
- Bottom-dock chevron direction now matches the action: down when open (collapse), up when closed
  (expand). Account money fields show `-` when the broker has not supplied a value.
- A `NOT_OK` web-socket handshake marks the feed/session stale, clears the previous day's RPNL and
  positions from the header, and the next Connect live calls `login_fresh` (forced TOTP) instead of
  reusing the rejected token. Account figures also reset at the IST day boundary.
- When the session is stale, a **Connect live** button appears next to the logged-in badge and hides
  after a successful reconnect.
- Kite market-data provider (live): `fv-feed::kite` implements the web ticker URL/headers,
  subscribe/unsubscribe/full-mode frames, the binary tick decoder (LTP, index quote, full, full+depth)
  and a reconnecting `run_forever`, plus a one-shot `probe`. `src-tauri::kite` loads
  `LATEST_KITE_ENC_KEY` and the user id, builds a cross-broker `INSTRUMENT` token map, verifies the
  session, and translates ticks into the shared quote-frame pipeline. Missing/expired sessions fall
  back to the default broker with a clear diagnostic; the app never logs in to Kite on its own.
  `FV_KITE_FEED=0` disables the provider.

### Phase 2x - fragment-aware broker routing (implemented)

- Startup loads `SCRIP.symbol → fragmentGroup` and `FRAGMENT_MAP.fragmentGroup → broker` from Mongo
  into the desktop backend. The map is cached for the session; changes are picked up on the next
  reload.
- Broker aliases are normalised: `fv` / `finvasia` / `shoonya` → Shoonya, `kite` / `zerodha` → Kite.
- Settings now has **Market data routing** with the default broker and live fragment-map counts.
  The default is stored in `broker-settings.json`.
- Watch add, Stocks card add, Index card add and option-chain load all resolve the instrument's
  underlying before subscribing.
- If the mapped broker is unavailable, the app falls back to the configured default (then Shoonya as
  a safety fallback), emits one warning per key, shows a toast and sets the `broker fallback` status
  badge.
- Existing subscriptions intentionally keep their current route until the next app reload.

### Phase 2y - Kite live routing (implemented)

- `begin_live` resolves Kite readiness before partitioning the subscription set, then opens the
  Shoonya and Kite sockets independently. Only instruments whose mapped broker is Kite *and* whose
  instrument has a Kite token go to Kite.
- Dynamic watch additions/removals are routed per key: subscribes go to exactly one provider,
  unsubscribes are mirrored to both so a route change cannot leave a stale subscription.
- Kite ticks are converted to the existing `Frame` shape and keyed by the Shoonya identity, so the
  quote book, coalescer, deltas, status counters and UI are unchanged.
- Diagnostics shows the real session state, accepted/rejected, mapped instruments, live subscription
  count and socket state, with a **Reload Kite session** action. The status bar shows a `kite` badge
  when the provider is ready.
- The provider is enabled by default and disabled with `FV_KITE_FEED=0`.

---

### Provenance of this document

| Evidence | Source |
|---|---|
| Assembly identities, versions, type/method/field counts | REA managed-artifact + managed-members inspection of the 11 assemblies listed in Â§1.1 |
| All type/method/field/string names quoted | CLI metadata of `Finvasia.exe`, `NorenPlugin.dll`, `NorenApi.dll`, `CozyMQ.dll`, `Plugins/*.dll` |
| `[ProtoContract]` = 317, `[ProtoMember]` = 5,485 | full scan of `NorenPlugin.dll` custom-attribute table |
| Endpoints and ports | `Finvasia.exe.config`, `NorenTrader.exe.config`, `SessionLogs/*.txt` (`COZY` lines) |
| Exchange-message flood ratios | line censuses of `SessionLog20251014T215103.txt` and `SessionLog20251023T221455.txt` |
| Scrip counts, master size, subscription cap | `UserSettings.json`, `ScripsData.json` (90.8 MB), `SessionLog*.txt` |
| Feature list | `doc/uft_document.chm` (20 chapters, decompiled) **plus** window/VM/API symbols in the binaries |
| MongoDB collections, doc counts, sample shapes, indexes | `mongo` shell queries against `127.0.0.1:27017` (Â§7.9) |
| WS protocol, rate limits, 1-connection rule | shoonya.com official API documentation |

*No target code was executed. All runtime numbers are taken from files the application wrote.*
