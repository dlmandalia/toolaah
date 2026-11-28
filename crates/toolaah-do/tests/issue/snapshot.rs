use toolaah_do::issue::TradeTerms;
use toolaah_ports::DoCreate;

use crate::{VAULT, block_on, ctx, t, world};

#[test]
fn issue_snapshot_escapes_strings() {
    let (issuer, store, _) = world();
    store.trade(7, "GST/\"26\"/77");
    store.lock().terms.insert(
        t(7),
        TradeTerms {
            rates: "a\"b\\c".to_string(),
            formula: "x\ny\rz\tw".to_string(),
            tax_config: "g\u{1}s\u{1f}t \u{20}é".to_string(),
        },
    );

    let r = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(7)], VAULT))).unwrap();
    let expected = concat!(
        r#"{"kind":"DO","vault_id":5,"invoice_no":"GST/\"26\"/77","trades":[{"trade_id":7,"#,
        r#""rates":"a\"b\\c","formula":"x\ny\rz\tw","tax_config":"g\u0001s\u001ft  é"}]}"#
    );
    assert_eq!(store.doc(r.id).versions[0].snapshot, expected);
}
