-- U0.4 domain: units and commodities (04-lld/00-contracts-db-domain.md §2, ADR-007).
-- Quantities are bigint at 1e-4 of the base unit; unit.to_gram is at 1e-4 g.

create table unit (
    unit_code text primary key,
    to_gram bigint not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table commodity (
    id bigint generated always as identity primary key,
    code text not null unique,
    name text not null,
    base_unit text not null references unit (unit_code),
    display_dp smallint,
    package_name text,
    package_qty bigint,
    weight_tolerance bigint not null,
    spot_const_a bigint,
    spot_const_b bigint,
    active boolean not null default true,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

insert into unit (unit_code, to_gram) values
    ('g', 10000),
    ('kg', 10000000);

-- silver: kg, 4 dp, 30 kg peti, 0.001 kg tolerance; gold: g, 1 g tolerance.
insert into commodity (code, name, base_unit, display_dp, package_name, package_qty, weight_tolerance, active) values
    ('silver', 'Silver', 'kg', 4, 'peti', 300000, 10, true),
    ('gold', 'Gold', 'g', null, null, null, 10000, true);
