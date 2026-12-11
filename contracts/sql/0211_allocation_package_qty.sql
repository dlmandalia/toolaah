-- U2.58 M12 allocation package_qty stamp and commodity r3 CHECK (04-lld/11-delta-v057-data.md v0.2 §1).
-- M4: the four steps below run in this exact order; do not re-sequence them.
-- Peti iff the allocation's stamped package_qty is not null; render never reads commodity.package_qty.

-- Step 1: a commodity with only one of package_name / package_qty would fail step 4; refuse to run.
do $$
begin
    if exists (select 1 from commodity where (package_name is null) <> (package_qty is null)) then
        raise exception 'commodity package_name and package_qty must both be set or both be null; fix the commodity package pair by hand before applying 0211_allocation_package_qty.sql';
    end if;
end
$$;

-- Step 2: new commits stamp this from the commodity row (CR-036); null means no peti (gold).
alter table allocation add column package_qty bigint null check (package_qty > 0);

-- Step 3: offline backfill of existing allocations from their trade's commodity.
update allocation a
set package_qty = c.package_qty
from trade t
join commodity c on c.id = t.commodity_id
where a.trade_id = t.id
  and a.package_qty is null
  and c.package_qty is not null;

-- Step 4: r3, gold has both null and a peti commodity has both set.
alter table commodity add constraint commodity_package_pair_ck check ((package_name is null) = (package_qty is null));
