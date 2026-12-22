-- #962 (CR-204, D-684, G7 F-3) M05 party_contact.number in the FR-74 normalized form.
-- ContactsCore::add used to store the number only trimmed, so a contact saved as +919... never
-- matched the WA sender lookup (jid_lookup PARTY_IDS_FOR_NUMBER_SQL, number = digits only) and a
-- party's own number in an lks_group chat resolved as staff. ContactsCore::add now stores the
-- normalize_number form (toolaah-party numbers_alias/numbers.rs); this file rewrites existing rows
-- the same way.
-- Rule, same as normalize_number: remove every ' ', '-', '(' and ')', then one leading '+'; the
-- result is valid only if it matches ^[0-9]{8,15}$. Rows whose result is not valid are neither
-- deleted nor updated.
-- Step 1 deletes every row whose valid normalized value equals that of a lower id of the same
-- party (already-normalized rows count), so only the lowest id of each group survives with its own
-- nickname and source_msg_id; nothing is merged (V14). No table references party_contact.
-- Step 2 rewrites each remaining valid row to its normalized value. Both steps run in one
-- transaction. A second run, or a run on normalized data, changes nothing.
-- Applied by the owner or superuser, never by toolaah_app. Privileges are unchanged (0219, 0230).
begin;

-- Step 1: collapse rows that normalize to the same number within a party, keeping the lowest id.
delete from party_contact d
using party_contact k
where k.party_id = d.party_id
  and k.id < d.id
  and regexp_replace(regexp_replace(d.number, '[ ()-]', '', 'g'), '^\+', '') ~ '^[0-9]{8,15}$'
  and regexp_replace(regexp_replace(k.number, '[ ()-]', '', 'g'), '^\+', '')
    = regexp_replace(regexp_replace(d.number, '[ ()-]', '', 'g'), '^\+', '');

-- Step 2: store the normalized value where it differs.
update party_contact
set number = regexp_replace(regexp_replace(number, '[ ()-]', '', 'g'), '^\+', '')
where regexp_replace(regexp_replace(number, '[ ()-]', '', 'g'), '^\+', '') ~ '^[0-9]{8,15}$'
  and regexp_replace(regexp_replace(number, '[ ()-]', '', 'g'), '^\+', '') <> number;

commit;
