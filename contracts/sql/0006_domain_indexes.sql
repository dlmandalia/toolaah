-- U0.4 domain: read indexes (04-lld/00-contracts-db-domain.md §6). event/msg_claim/outbox indexes are U0.5.

create index trade_counterparty_day_ix on trade(counterparty_id, trade_day);
create index trade_commodity_side_price_ix on trade(commodity_id, side, price_state) where not void;
create index allocation_trade_state_ix on allocation(trade_id, state);
create index allocation_delivery_date_ix on allocation(delivery_date);
create index doc_version_doc_ver_ix on doc_version(doc_id, ver desc);
