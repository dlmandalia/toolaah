-- U0.4 domain: legal entities and parties (04-lld/00-contracts-db-domain.md §2).

create table legal_entity (
    id bigint generated always as identity primary key,
    name text not null,
    gstin text not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table party (
    id bigint generated always as identity primary key,
    code text not null unique,
    display_name text not null,
    legal_entity_id bigint not null references legal_entity (id),
    tds_rate_bp int not null default 10,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table party_role (
    id bigint generated always as identity primary key,
    party_id bigint not null references party (id),
    role text not null check (role in ('client', 'supplier')),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (party_id, role)
);

create table party_alias (
    id bigint generated always as identity primary key,
    party_id bigint not null references party (id),
    alias_norm text not null unique,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table party_number (
    id bigint generated always as identity primary key,
    party_id bigint not null references party (id),
    wa_number text not null unique,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table party_gst_co (
    id bigint generated always as identity primary key,
    party_id bigint not null references party (id),
    legal_entity_id bigint not null references legal_entity (id),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);
