-- CR-202 (#951) D-682, CR-198 D1: toolaah_app UPDATE grant on invoice_bind_prompt. BIND_PROMPT_SHARE
-- (txn.md §3 R2-3) takes a FOR SHARE row lock in the confirm txns, and PostgreSQL needs UPDATE (or
-- DELETE/TRUNCATE) for a row-lock clause, so with 0208's SELECT, INSERT only every confirm failed 42501
-- (evidence/CR-198/defects.md D1). The UPDATE is for the share lock only: trg_bind_prompt_immutable
-- rejects every UPDATE, so the token rows stay write-once. The trigger is created before the grant, so
-- the table never has UPDATE granted without the guard. DELETE, TRUNCATE, TRIGGER and REFERENCES stay
-- revoked. Applied by the owner or superuser, never by toolaah_app.
create function bind_prompt_immutable() returns trigger
language plpgsql security invoker as $$
begin
    raise exception 'toolaah:bind_prompt_immutable' using errcode = 'P0001';
end
$$;

create trigger trg_bind_prompt_immutable
    before update on invoice_bind_prompt
    for each row execute function bind_prompt_immutable();

comment on trigger trg_bind_prompt_immutable on invoice_bind_prompt is 'toolaah:bind_prompt_immutable; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';

grant update on invoice_bind_prompt to toolaah_app;
revoke delete, truncate, trigger, references on invoice_bind_prompt from toolaah_app, public;
