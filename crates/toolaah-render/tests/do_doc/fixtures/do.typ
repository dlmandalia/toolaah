// U1.30 fixture DO template (FR-100): prints the DO no. and the linked
// invoice no. and places the stamp image by its sha256.
#import "/do_doc.typ": do_no, invoice_no, model
#set page(width: 120mm, height: 60mm, margin: 8mm)
#set text(font: "Libertinus Serif", size: 11pt)

= Delivery Order

DO no.: #do_no \
Invoice no.: #invoice_no

#image("/assets/dc7168281ef09f2fc64815d496296c58e93743803307a0ce6d610769c0c67528", width: 12mm)
