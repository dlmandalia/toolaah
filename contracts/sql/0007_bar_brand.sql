-- U0.12 bar brand and supplier for the FR-102 duplicate bar key (Lakshmana decision 2026-11-27).
-- brand is the refiner/mint stamped on the bar, never commodity_id. bar_no stays raw text so leading zeros are kept.

-- Existing bars have no brand source; refuse to run rather than invent one.
do $$
begin
    if exists (select 1 from bar) then
        raise exception 'existing bar rows have no brand source; fix them by hand before applying 0007_bar_brand.sql';
    end if;
end
$$;

alter table bar
    add column brand text not null,
    add column brand_norm text not null generated always as (lower(btrim(brand))) stored,
    add column supplier_party_id bigint not null references party (id);

-- 23505 on this index is the FR-102 duplicate bar; its API error mapping belongs to U1.19.
create unique index bar_dup_key_uq on bar(supplier_party_id, brand_norm, bar_no) where distinct_of is null;
