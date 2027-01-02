/** The prototype's Overview figures, as `GET /v1/status` and `GET /v1/pending` pages (CR-220). */
export const STATUS_ITEMS = [
  {
    kind: "position",
    commodity_code: "gold",
    unit_code: "kg",
    remaining_nominal: "2.400",
    sales_nominal: "1.400",
    purchases_nominal: "1.000",
  },
  {
    kind: "position",
    commodity_code: "silver",
    unit_code: "kg",
    remaining_nominal: "180.000",
    sales_nominal: "120",
    purchases_nominal: "60",
  },
  { kind: "desk", awaiting_receipt_count: 3, sales_count: 4, purchases_count: 2 },
];

export const PENDING_ITEMS = [
  { kind: "rate_pending", booking_count: 2 },
  { kind: "delivery_ready", delivery_ref: "DL-2041", party_name: "Shree Metals Pvt Ltd", detail: "1 silver peti" },
  { kind: "stock_import", import_count: 1, detail: "Mixed gold / silver packing list" },
];

/**
 * `#content` of the prototype after go('Overview') (design/prototype/screens/index.html render()),
 * with its inline `onclick` handlers dropped, and without its Daily desk manual-receipts paragraph
 * (payments are outside v1; ADR-052, 2027-01-02, CR-222).
 */
export const PROTOTYPE_OVERVIEW_HTML =
  '<div class="grid">' +
  '<article class="panel"><div class="eyebrow">Gold remaining nominal</div><div class="stat">2.400 kg</div><small>Sales 1.400kg · purchases 1.000kg</small></article>' +
  '<article class="panel"><div class="eyebrow">Silver remaining nominal</div><div class="stat">180.000 kg</div><small>Sales 120kg · purchases 60kg</small></article>' +
  '<article class="panel"><div class="eyebrow">Awaiting client receipt</div><div class="stat">3</div><small>Selected is distinct from delivered</small></article>' +
  "</div>" +
  '<div class="two">' +
  '<article class="panel"><h2>Needs your attention</h2>' +
  '<div class="row"><div><strong>2 bookings await Reference Rate</strong><br><small>Premium agreed; pricing still pending</small></div><div><button>Fix rates</button></div></div>' +
  '<div class="row"><div><strong>DL-2041 · Ready for allocation</strong><br><small>Shree Metals Pvt Ltd · 1 silver peti</small></div><div><button>Prepare delivery</button></div></div>' +
  '<div class="row"><div><strong>1 stock import needs review</strong><br><small>Mixed gold / silver packing list</small></div><div><button>Review import</button></div></div>' +
  "</article>" +
  '<article class="panel"><h2>Daily desk</h2><p class="stat">07 <small>Nov</small></p><p>4 sales · 2 purchases</p><button>Open today</button></article>' +
  "</div>";

export type Call = { url: string; init: RequestInit };

export function json(status: number, body: unknown, type = "application/json"): Response {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": type } });
}

export const PROBLEM_500 = {
  type: "urn:toolaah:err:INTERNAL",
  title: "INTERNAL",
  status: 500,
  code: "INTERNAL",
  code_num: 3000,
  trace_id: "trace-synthetic",
};

/** The Saturday 7 Nov 2026 IST clock the prototype's header shows. */
export const PROTOTYPE_NOW = new Date("2026-11-07T04:30:00Z");
