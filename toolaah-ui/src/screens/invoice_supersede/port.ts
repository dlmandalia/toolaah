/**
 * The FR-156 bind prompt and the UI supersede confirm (FR-152, FR-155, FR-156, FR-2).
 *
 * The shapes mirror 04-lld/09-delta-v048-api.md §1 and contracts/openapi/paths/invoice.yaml. They are
 * declared here because src/api/gen has no invoice operations yet (paths/invoice.yaml is not referenced
 * from core-v1.yaml); switching to the generated types is merger work (evidence/U2.53/defects.md). The
 * actor is the structured FR-2 UI actor `{user, device_id}` (same defects file).
 */

/** The declared UI user name and device id (FR-2). */
export type UiActor = { user: string; device_id: string };

/** RFC 9457 problem body with `code` and `code_num`. */
export type Problem = { status: number; code: string; code_num: number; detail?: string; trace_id: string };

/** Every answer the contract lists resolves; a network failure rejects the promise. */
export type Answer<T> = { status: 200 | 201; data: T } | { status: number; error: Problem };

export type WriteHeader = { "Idempotency-Key": string; "X-Source": "ui" };

/** `POST /v1/invoices/{id}/bind-prompt`; `id` is the new invoice. */
export type BindPromptArgs = {
  path: { id: number };
  header: WriteHeader;
  body: { old_invoice_id: number; actor: UiActor };
};

/** 201 on the first prompt, 200 with the same token on a repeat. */
export type BindPrompt = { token: string; prompt: string };

/** `POST /v1/invoices/confirm`. */
export type ConfirmArgs = {
  header: WriteHeader;
  body: {
    old_invoice_id: number;
    new_invoice_id: number;
    bind_token: string;
    expected_versions: { old: number; new: number };
    actor: UiActor;
  };
};

export type Confirmed = { old: "SUPERSEDED"; new: "CURRENT"; adjust_id?: number };

/** The calls this screen may make. */
export interface InvoiceSupersedeClient {
  createInvoiceBindPrompt(args: BindPromptArgs): Promise<Answer<BindPrompt>>;
  confirmInvoiceSupersede(args: ConfirmArgs): Promise<Answer<Confirmed>>;
}
