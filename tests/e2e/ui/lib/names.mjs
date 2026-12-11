// Every element name the flows use, taken from the in-repo prototype
// design/prototype/screens/index.html (ADR-024 ruling on #169: write the
// flows against the prototype names now). `npm run names` proves each one
// resolves in the prototype. When toolaah-ui lands, the follow-up maps names
// here, in this one file, and the prototype stays the source of truth.

export const NAMES = {
  nav: { role: 'navigation', name: 'Main navigation' },
  // nav buttons (prototype `names` array; Deliveries is labelled
  // 'Delivery Dashboard')
  deliveryDashboard: 'Delivery Dashboard',
  // booking panel on a ledger page: <article> holding the booking ref
  editBooking: 'Edit booking',
  // booking dialog (SCR-07) fields, by label text
  qtyKg: 'Nominal quantity (kg)',
  premium: 'Premium / discount (₹ per basis)',
  saveBooking: 'Save illustrative booking',
  // delivery panel (SCR-10): allocation impact
  allocatedActual: 'Allocated actual',
  // feedback: #toast role=status in the prototype
  feedbackRoles: ['status', 'alert'],
  // prototype login (SCR-01). FR-1: the product has no login at all.
  loginSubmit: 'Enter demo workspace',
};

// Prototype demo data used only by the names check.
export const PROTOTYPE_REF = 'BK-S-1042';
