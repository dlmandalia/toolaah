-- U0.4 domain: assets, vaults, issuers, documents, series, templates (04-lld/00-contracts-db-domain.md §4, ADR-016).

create table asset (
    sha256 bytea primary key,
    size int not null check (size <= 10485760),
    chunks int not null,
    mime text not null,
    state text not null check (state in ('UPLOADING', 'COMPLETE')),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table asset_chunk (
    sha256 bytea not null references asset (sha256),
    seq int not null,
    bytes bytea not null check (octet_length(bytes) <= 65536),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    primary key (sha256, seq)
);

alter table receipt add constraint receipt_packing_list_asset_fkey
    foreign key (packing_list_asset) references asset (sha256);

create table vault (
    id bigint generated always as identity primary key,
    name text not null,
    delivery_method text null check (delivery_method in ('email', 'whatsapp', 'manual')),
    method_cfg jsonb not null default '{}',
    active boolean not null default true,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table issuer (
    id bigint generated always as identity primary key,
    legal_co text not null,
    gstin text not null,
    fy_series text not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table doc (
    id bigint generated always as identity primary key,
    kind text not null check (kind in ('DO', 'PROFORMA', 'ALLOTMENT', 'PACKING_LIST', 'AUTHORITY_LETTER')),
    issuer_id bigint null references issuer (id),
    vault_id bigint null references vault (id),
    number text null,
    delivery_date date null,
    current_ver int not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- One allotment doc per delivery date; its versions are doc_version rows (FR-123).
create unique index doc_allotment_date_uq on doc(delivery_date) where kind = 'ALLOTMENT';

create table doc_version (
    id bigint generated always as identity primary key,
    doc_id bigint not null references doc (id),
    ver int not null,
    asset_sha256 bytea not null references asset (sha256),
    state text not null check (state in ('DRAFT', 'ISSUED', 'SUPERSEDED', 'SENT')),
    template_ver int not null,
    snapshot jsonb not null,
    supersedes_ver int null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (doc_id, ver)
);

create table series (
    id bigint generated always as identity primary key,
    issuer_id bigint not null references issuer (id),
    kind text not null,
    fy text not null,
    next_no int not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (issuer_id, kind, fy)
);

-- Append-only: a change is a new ver row (FR-119, FR-121, FR-122).
create table template (
    id bigint generated always as identity primary key,
    kind text not null,
    vault_id bigint null references vault (id),
    issuer_id bigint null references issuer (id),
    ver int not null,
    body_typst text null,
    xlsx_layout jsonb null,
    asset_shas bytea[] not null default '{}',
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique nulls not distinct (kind, vault_id, issuer_id, ver)
);

-- delivery_method stays NULL until confirmed per vault; Gift City is inactive until confirmed.
insert into vault (name, delivery_method, method_cfg, active) values
    ('Brinks India Private Limited, Ahmedabad', null, '{}', true),
    ('Brink''s India Private Limited, Gift City', null, '{}', false);
