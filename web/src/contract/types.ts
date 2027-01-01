// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

/**
 * Goes in a body, because addresses stay in logs.
 */
export type AboutCode = {
  code: Secret,
};

/**
 * The laws are in docs/contrato.md.
 */
export type Activity = {
  "producer": ProducerOf
}
  | "private_security"
  | "construction"
  | "real_estate"
  | "travel_agency"
  | {
  "local_lodging": string
}
  | "freight_forwarder"
  | "tourist_activities"
  | {
  "other": string
}
  | {
  "unknown": UnknownActivity
};

/**
 * Who wrote a draft.
 */
export type Actor = {
  "kind": "person",
  "name": string
}
  | {
  "kind": "service",
  "name": string
};

/**
 * A company that came from a copy doesn't know the codes that were used after it.
 */
export type AsksIfUsed = "never"
  | "if_changed"
  | "always";

/**
 * Why a document or a receipt is cancelled. It never comes back.
 */
export type CancelDocument = {
  /**
   * Up to 50 characters, for SAF-T (Portaria n.º 302/2016, annex I, 4.1.4.3.3 and 4.4.4.9.3).
   */
  reason: string,
  /**
   * The `original_printed` that the person saw, or `true` if they say that it left: after restoring a backup, the
   * server may not know. If someone took the original in the meantime, nothing is cancelled
   * (`original_was_printed`): this person was never asked where it is.
   */
  original_printed: boolean,
  /**
   * The person says that the original never got to the customer, or came back. It can't stay with
   * them (AT, frequently asked question 2764). Asking the same of a receipt is our choice
   * (docs/duvidas-at.md, 5.13). It's only asked for if `original_printed`. Otherwise it's `false`: nobody
   * has to say that something came back if it never left.
   */
  original_recovered: boolean,
  /**
   * The warnings that the person saw and accepted.
   */
  confirmed: Array<Warning>,
};

export type Cancellation = {
  /**
   * Local time, as `YYYY-MM-DDThh:mm:ss`.
   */
  system_entry_date: string,
  user_code: string,
  reason: string,
};

/**
 * What an administrator can change. Documents that were already issued stay as they are.
 */
export type ChangeCompany = {
  name: string,
  address: string,
  city: string,
  postal_code: string,
  /**
   * `Europe/Lisbon`, `Atlantic/Madeira` or `Atlantic/Azores`.
   */
  time_zone: string,
};

/**
 * The screen says that this is where the customers answer. By itself, so that a screen that doesn't show it never erases
 * it.
 */
export type ChangeCompanyEmail = {
  /**
   * Only one. `null` to take it away.
   */
  email: string | null,
};

/**
 * By itself, so that a screen that doesn't show it never erases it.
 */
export type ChangeParticulars = {
  particulars: Particulars,
  /**
   * Someone was asked for the equity again, and it's still this. Otherwise, the same answer as before stays as old as it
   * was, and is refused with another capital (`capital_changed`).
   */
  confirms_equity: boolean,
};

export type ChangePassword = {
  current: Secret,
  new: Secret,
};

export type ChangePerson = {
  name: string,
  role: Role,
};

/**
 * Why the server said no.
 */
export type Code = "invalid_request"
  | "signed_out"
  | "other_entry"
  | "wrong_credentials"
  | "wrong_password"
  | "must_change_password"
  | "not_allowed"
  | "other_site"
  | "not_found"
  | "draft_changed"
  | "needs_confirmation"
  | "series_closed"
  | "series_before_certificate"
  | "company_stopped"
  | "key_reused"
  | "key_not_proved"
  | "no_producer"
  | "newer_document"
  | "login_taken"
  | "user_code_taken"
  | "already_invited"
  | "invitation_used"
  | "last_administrator"
  | "code_for_oneself"
  | "needs_invitation"
  | "already_issued"
  | "receipt_changed"
  | "nothing_to_export"
  | "year_takes_too_long"
  | "already_replaced"
  | "replacement_changed"
  | "email_changed"
  | "series_already_created"
  | "draft_deleted"
  | "draft_issued"
  | "changed_meanwhile"
  | "too_large"
  | "invalid_draft"
  | "invalid_receipt"
  | "invalid_replacement"
  | "invalid_fields"
  | "invalid_period"
  | "invalid_code"
  | "precondition_required"
  | "too_many_attempts"
  | "internal_error"
  | "try_again"
  | "company_unavailable"
  | "second_copy_stopped"
  | "month_takes_too_long"
  | "signing_unavailable";

/**
 * What a code is for, so that the screen knows what to ask.
 */
export type CodeUse = {
  "for": "invitation",
  company_name: string,
  name: string,
}
  | {
  "for": "recovery",
  login: string,
};

export type Company = {
  id: string,
  /**
   * To send when changing it.
   */
  revision: number,
  /**
   * It never changes. Another NIF is another company.
   */
  nif: string,
  name: string,
  address: string,
  city: string,
  postal_code: string,
  /**
   * Where the customers answer, when they get a document by email. `null` while nobody wrote it, and then nothing can be
   * sent. `ChangeCompanyEmail` changes it.
   */
  email: string | null,
  /**
   * Whoever changed it last, or took it away. The screen says it beside the address: whoever changes it gets the answers.
   * `null` if nobody ever did.
   */
  email_changed: CompanyEmailChange | null,
  /**
   * Nothing can be sent. It came with a copy of the database that was put back, and someone may have changed it after the
   * copy was made. An administrator says that it's still right by saving it again, also with the same address.
   */
  email_is_from_a_copy: boolean,
  /**
   * Such as `Europe/Lisbon`. Documents have the local time of the company.
   */
  time_zone: string,
  /**
   * `ChangeParticulars` changes them.
   */
  particulars: Particulars,
  /**
   * The answer about the equity is of another balance, so ask an administrator for it again. Until then, the one from
   * before counts.
   */
  equity_due: boolean,
  /**
   * `particulars` as they will be on paper, once the documents are of the company. The ones for training never have
   * them: their header is of who makes the program.
   */
  lines: CompanyLines,
  cash_vat: boolean,
  /**
   * Of whoever is asking.
   */
  role: Role,
  /**
   * Nothing can be issued, because a document was changed.
   */
  stopped: boolean,
  /**
   * Documents aren't real invoices. The screens always have to say so.
   */
  training: boolean,
  /**
   * The year whose VAT rates nobody looked at yet in the records of the products, such as 2027. `null` once someone
   * did, if no product from before this year has a reduced, intermediate or normal rate, while the company is stopped,
   * and always for whoever only issues. Never say which products changed: the
   * program doesn't know (docs/contrato.md).
   */
  rates_to_review: number | null,
};

export type CompanyEmailChange = {
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
};

export type CompanyKind = "sole_trader"
  | "limited_by_quotas"
  | "limited_by_shares"
  | "general_partnership"
  | "limited_partnership"
  | "partnership_by_shares"
  | "individual_establishment"
  | "cooperative"
  | "foreign_branch"
  | "other_entity";

/**
 * The screen shows them as they are, and never writes its own.
 */
export type CompanyLines = {
  /**
   * Under the NIF, on every page. `null` if there is nothing to say.
   */
  company: string | null,
  /**
   * At the end, each one in all the width of the paper.
   */
  registrations: Array<string>,
};

/**
 * Whoever runs the program, or helps the people who use it. At least one of these isn't `null`. A page shows them as
 * text, and only makes a link of the email and of the phone.
 */
export type Contact = {
  name: string | null,
  /**
   * Only letters, digits and `@._+-`. The link is `mailto:` and this, with `%2B` for each `+`: some programs read it
   * as a space (RFC 6068, 5).
   */
  email: string | null,
  /**
   * Digits, with a space between some of them, and maybe a `+` first. The link is `tel:` and this without the spaces.
   */
  phone: string | null,
};

/**
 * What is left to correct in an invoice, after the notes that still count.
 */
export type Correctable = {
  /**
   * The invoice.
   */
  id: string,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  date: Day,
  /**
   * The series of the note has to be the same in this.
   */
  cash_vat: boolean,
  /**
   * It isn't corrected any more.
   */
  cancelled: boolean,
  /**
   * It doesn't take any other credit note (Despacho n.º 8632/2014, 3.3.7). A debit note still fits.
   */
  credited: boolean,
  /**
   * The notes that still count. The invoice can only be cancelled after all of them (3.3.8).
   */
  notes: Array<DocumentReference>,
  /**
   * What is left at each rate.
   */
  left: Array<Tax>,
  lines: Array<CorrectableLine>,
};

/**
 * A line of an invoice, and what is left of it. An amount that can't be worked out is `null`.
 */
export type CorrectableLine = {
  /**
   * From 1.
   */
  line_number: number,
  description: string,
  unit: string,
  /**
   * As in the invoice, like the next two.
   */
  quantity: Decimal,
  unit_price: Decimal,
  discount_percent: Decimal,
  tax_region: string,
  /**
   * The rate it has now, if a note already corrected it.
   */
  vat_category: VatCategory,
  vat_percent: Decimal,
  exemption_code: string | null,
  /**
   * The units that didn't come back.
   */
  units_left: Decimal | null,
  /**
   * What can still be credited, without VAT and not rounded.
   */
  value_left: Decimal | null,
  /**
   * What each unit that is left costs now, without VAT, with the discount. Only notes that change the price
   * change it, and not the units that came back. If a note changed only some of them, it's the average, so
   * the right price is always for all the units that are left. `null` if there are none.
   */
  unit_price_now: Decimal | null,
  /**
   * The part of `value_left` that is of units that came back for less than they cost. Nothing in
   * `unit_price_now` says it, and `everything` takes it.
   */
  left_of_returned: Decimal | null,
};

/**
 * The line of an invoice that a line of a note corrects.
 */
export type CorrectedLine = {
  /**
   * From 1.
   */
  line_number: number,
  quantity: Decimal,
  unit_price: Decimal,
  discount_percent: Decimal,
  exemption_mention: string | null,
  /**
   * The units that came back, in the credit notes that still count.
   */
  returned_quantity: Decimal,
  /**
   * What those notes took from the line, without VAT and not rounded.
   */
  credited_net: Decimal,
};

/**
 * What goes in the address to count products.
 */
export type CountProducts = {
  /**
   * The one of the list, so that the numbers are the ones of what is there. `null` for all of the company.
   */
  q: string | null,
};

export type CreateSeries = {
  kind: SeriesKind,
  code: string,
  /**
   * Always `null` today, or it's refused with `only_with_certificate`. It's the place of the code that the AT gives when
   * someone communicates a series, and the ones for training have none.
   */
  validation_code: string | null,
  /**
   * Whether the person said that the company never used this code. It only counts when the screen had to ask.
   */
  confirms_never_used: boolean,
};

/**
 * What a product costs now. It's what the record says or, if it says nothing, the price of the last sale to any
 * customer. `null` if neither does. What a line proposes is another thing, because it's for one customer.
 */
export type CurrentPrice = {
  /**
   * Without VAT, and before the discount.
   */
  unit_price: Decimal,
  source: ProposalSource,
  /**
   * The date of the invoice. `null` if it's from the record.
   */
  sold_on: Day | null,
};

/**
 * The same for the VAT. The two can be from different sales. It's `null` in a product that was never sold, or only given
 * for free without VAT, and whose record says nothing.
 */
export type CurrentVat = {
  /**
   * `null` if nobody knows it, although it was sold. `source` says why.
   */
  vat_category: VatCategory | null,
  source: VatSource,
  /**
   * As in a price. If a note corrected the VAT, it's still the date of the invoice.
   */
  sold_on: Day | null,
};

export type Customer = {
  id: string,
  code: string,
  /**
   * Without the country. `null` if it isn't known.
   */
  nif: string | null,
  /**
   * `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
   */
  name: string | null,
  /**
   * `null` if it isn't known, as in the other three.
   */
  address: string | null,
  city: string | null,
  postal_code: string | null,
  /**
   * Two letters, such as `PT`.
   */
  country: string | null,
  /**
   * Whether they are a taxable person for VAT, which includes whoever works for themselves. `null`
   * if nobody knows. It only changes the warnings, and never goes to a document.
   */
  is_taxable_person: boolean | null,
};

export type CustomerAnswer = {
  said: EmailAnswer,
  /**
   * Of whoever wrote it down.
   */
  user_code: string,
  /**
   * When they wrote it down, in seconds since 1970 (UTC). The customer may have said it before.
   */
  at: number,
};

/**
 * Who the invoice is for. A final consumer has to be chosen, so that nobody issues an invoice
 * without a customer by mistake.
 */
export type CustomerChoice = "missing"
  | "final_consumer"
  | {
  "record": string
};

/**
 * Where a customer receives documents by email, and what they said about it. It's never in a document, in a list or in
 * the logs. The address does go in SAF-T, because the law wants there all that the program knows (Portaria n.º 302/2016,
 * annex I, 1(d) and 2.2.10), and the screen says so where someone writes it.
 */
export type CustomerEmail = {
  /**
   * To send when saving it. It isn't the one of the record. `null` while nobody ever wrote one, and then whoever saves
   * it sends `If-None-Match: *`.
   */
  revision: number | null,
  email: string | null,
  /**
   * Only for this address: with another one, someone has to ask again. `null` without an address.
   */
  answer: CustomerAnswer | null,
  /**
   * Nothing can be sent, even if they accepted. This came with a copy of the database that was put back, and the
   * customer may have changed the address or taken it back after the copy was made. Saving it again, also with the same
   * content, says that it's still right.
   */
  is_from_a_copy: boolean,
};

/**
 * What someone saved once. It never goes away: the agreements have to be available to the AT (Decreto-Lei n.º 28/2019,
 * article 14). Only the address in it can be erased.
 */
export type CustomerEmailChange = {
  revision: number,
  /**
   * `null` if they took it away, or if it was `erased`.
   */
  email: string | null,
  /**
   * `null` if they took the address away.
   */
  answer: EmailAnswer | null,
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
  /**
   * The address was there, and someone erased it.
   */
  erased: ErasedEmail | null,
};

/**
 * A day, as `YYYY-MM-DD`. Also any text, for the same reason as in `Decimal`.
 */
export type Day = string;

/**
 * An exact amount, quantity or percentage, such as `12.50`. It's always text: as a number, a
 * browser would round it.
 *
 * It takes any text. The server says which ones it can't save or issue, with the line and the field
 * of each one.
 */
export type Decimal = string;

/**
 * A document as it was issued. The PDF is what goes to the customer.
 */
export type Document = {
  /**
   * The one of the draft it came from.
   */
  id: string,
  series_id: string,
  kind: DocumentKind,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  atcud: string,
  date: Day,
  /**
   * Local time, as `YYYY-MM-DDThh:mm:ss`.
   */
  system_entry_date: string,
  user_code: string,
  cash_vat: boolean,
  training: boolean,
  customer: DocumentCustomer,
  /**
   * What a note corrects. `null` in an invoice.
   */
  corrects: DocumentCorrection | null,
  /**
   * The invoice that was wrong, in the one that was issued in its place. The PDF says it too.
   */
  replaces: ReplacedInvoice | null,
  /**
   * The invoice that is in the place of this one, if it still counts.
   */
  replaced_by: DocumentReference | null,
  lines: Array<DocumentLine>,
  totals: Totals,
  /**
   * What is still to be received, as in `OutstandingDocument`: zero in an invoice that was paid or fully
   * credited. `null`, like the next one, in what isn't received by itself: credit notes, and documents
   * that were cancelled.
   */
  outstanding: Decimal | null,
  /**
   * What the credit notes and the receipts have above the total. The program doesn't know if it was
   * already given back.
   */
  to_return: Decimal | null,
  /**
   * The tax that the customer withheld of this invoice, in the receipts that count or in the invoice-receipt itself. `null` if they withheld nothing, and never
   * zero.
   * Whoever sold never received it, and it's in `to_return` as if they had. So nobody gives it back without asking an
   * accountant: how it's put right depends on what the customer did with it, and the program doesn't know that.
   * Nothing says how much of `to_return` it is, unless all of the invoice is to return.
   * Also `null` where `to_return` is.
   */
  withheld: Decimal | null,
  /**
   * What is still to be received in all the debit notes of this invoice, as in `InvoiceAfter`. Each one is received by
   * itself, and isn't in `outstanding`. The screen never adds them up. `null` in a note, and in what was cancelled.
   */
  outstanding_in_debit_notes: Decimal | null,
  /**
   * How it was paid, only in an invoice-receipt (`FR`), as the next two. With what was withheld, it gives the total.
   */
  payments: Array<Payment>,
  withholdings: Array<DocumentWithholding>,
  /**
   * As in `ReceiptContent`.
   */
  waives_withholding: boolean,
  /**
   * `null` if it still counts. Whoever shows a cancelled one has to say so.
   */
  cancellation: Cancellation | null,
  /**
   * The original already left, as a PDF or by email, so the next one won't be the original.
   */
  original_printed: boolean,
};

export type DocumentCorrection = {
  /**
   * The invoice.
   */
  id: string,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  reason: string,
};

/**
 * As it was printed, even if the customer changed since then.
 */
export type DocumentCustomer = {
  /**
   * `null` for a final consumer.
   */
  id: string | null,
  nif: string,
  /**
   * `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
   */
  name: string | null,
  /**
   * `null` if it wasn't known, as in the other three.
   */
  address: string | null,
  city: string | null,
  postal_code: string | null,
  country: string | null,
};

/**
 * What the screen shows before sending a document or a receipt, and what was already sent of it.
 */
export type DocumentEmails = {
  /**
   * Of `next` and of `sent`, as they are here. It goes back in `SendByEmail`.
   */
  fingerprint: string,
  /**
   * What would go now. `null` if it can't, and then `problems` says why.
   */
  next: NextEmail | null,
  /**
   * Everything that keeps it from going. Each one is another thing to do.
   */
  problems: Array<FieldProblem>,
  /**
   * The first one comes first.
   */
  sent: Array<SentEmail>,
  /**
   * A copy of the database was put back after this document was issued, so someone may have sent it and it isn't in
   * `sent`. The screen says so, also when `sent` is empty.
   */
  may_have_been_sent: boolean,
};

/**
 * `InvoiceType` in SAF-T.
 */
export type DocumentKind = "FT"
  | "FS"
  | "FR"
  | "ND"
  | "NC";

export type DocumentLine = {
  product_id: string,
  product_code: string,
  description: string,
  unit: string,
  quantity: Decimal,
  /**
   * Without VAT.
   */
  unit_price: Decimal,
  discount_percent: Decimal,
  tax_region: string,
  vat_category: VatCategory,
  vat_percent: Decimal,
  /**
   * Such as `M07`. `null` if there is VAT.
   */
  exemption_code: string | null,
  /**
   * Why there is no VAT, as it was printed.
   */
  exemption_mention: string | null,
  tax_point_date: Day,
  /**
   * The line of the invoice, from 1. `null` outside notes, as in the other two.
   */
  corrects_line: number | null,
  /**
   * Whether the customer gave the units back. If not, only the price changes.
   */
  units_returned: boolean | null,
  /**
   * Only in lines that correct just the VAT.
   */
  vat_correction: VatCorrection | null,
  /**
   * The same that `checkDraft` said before it was issued.
   */
  amounts: LineAmounts,
};

export type DocumentReference = {
  id: string,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
};

export type DocumentSummary = {
  id: string,
  series_id: string,
  /**
   * Notes are here too, and are never shown as invoices.
   */
  kind: DocumentKind,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  date: Day,
  /**
   * Seconds since 1970 (UTC). `null` if someone put something that isn't a time in the database.
   */
  saved_at: number | null,
  /**
   * `null` for a final consumer.
   */
  customer_id: string | null,
  /**
   * `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
   */
  customer_name: string | null,
  customer_nif: string,
  net: Decimal,
  vat: Decimal,
  gross: Decimal,
  /**
   * Whoever shows it has to say so.
   */
  is_cancelled: boolean,
  /**
   * The invoice that a note corrects. `null` in an invoice.
   */
  corrects: DocumentReference | null,
  /**
   * Some credit note over this invoice still counts, even if it's only for part of it. Then it isn't
   * offered as the last invoice of the customer.
   */
  is_credited: boolean,
  /**
   * As in `Document`.
   */
  outstanding: Decimal | null,
  to_return: Decimal | null,
};

/**
 * As [`Withholding`], but it's always of the document that has it.
 */
export type DocumentWithholding = {
  kind: WithholdingKind,
  description: string,
  amount: Decimal,
};

/**
 * If `corrects` isn't `null`, it's a credit or debit note, and never an invoice. The screen has to say
 * so, and saves it with `saveNote`.
 */
export type Draft = {
  id: string,
  /**
   * Changes each time it's saved. Whoever saves it sends the one they read.
   */
  revision: number,
  /**
   * `null` in the ones from before this was kept.
   */
  created_by: Actor | null,
  changed_by: Actor | null,
  /**
   * Seconds since 1970 (UTC). `null` in the ones from before this was kept, until someone saves them.
   */
  changed_at: number | null,
  /**
   * Of everything that would go to the document. Also changes if the customer or a product does.
   * Whoever issues sends the one they saw.
   */
  fingerprint: string,
  series_id: string,
  cash_vat: boolean,
  /**
   * `null` for the day in which it's issued.
   */
  date: Day | null,
  /**
   * The day it would have if it was issued now. `null` if it has a date. The fingerprint changes
   * with it.
   */
  today: Day | null,
  /**
   * `null` for a final consumer, or while nobody chose.
   */
  customer: Customer | null,
  /**
   * Nobody chose yet, so it can't be issued.
   */
  customer_missing: boolean,
  /**
   * The invoice that a note corrects.
   */
  corrects: DraftCorrection | null,
  lines: Array<DraftLine>,
  /**
   * What was already received, as in `SaveDraft`. Whoever saves the draft sends it back, even if it doesn't show it.
   */
  payments: Array<DraftPayment>,
  withholdings: Array<DraftWithholding>,
  waives_withholding: boolean,
};

/**
 * What would happen if the draft was issued now. Nothing is saved.
 */
export type DraftCheck = {
  /**
   * Of the draft that was checked, as in `Draft`.
   */
  revision: number,
  fingerprint: string,
  /**
   * The date the document would have. Without one in the draft, it's today.
   */
  date: Day,
  /**
   * Everything that keeps it from being issued.
   */
  problems: Array<FieldProblem>,
  /**
   * What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
   */
  warnings: Array<FieldProblem>,
  /**
   * The ones that whoever issues has to confirm.
   */
  to_confirm: Array<Warning>,
  /**
   * One for each line of the draft, in the same order. Even if other lines have something wrong.
   */
  lines: Array<LineAmounts>,
  /**
   * `null` while they can't be calculated, and in a note with a line that asks for more than what is left.
   */
  totals: Totals | null,
  /**
   * Only in an invoice-receipt: what the payments have to add up to, already without what the customer withheld. It's
   * how much a payment with a `null` amount is, so the screen shows it. `null` while nobody can tell, and if there is
   * nothing left to receive.
   */
  to_receive: Decimal | null,
  /**
   * Only in a note. `null` in an invoice, without `totals`, and while there is a problem that can change it: in the
   * lines, in the series or in what the note corrects.
   */
  invoice_after: InvoiceAfter | null,
};

/**
 * The invoice of a note, and what other notes already took from it.
 */
export type DraftCorrection = {
  id: string,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  date: Day,
  reason: string | null,
  /**
   * Someone says that the price was agreed or announced without VAT.
   */
  price_without_vat: boolean,
  cancelled: boolean,
  taxes: Array<Tax>,
  /**
   * The sum of the credit notes that still count, without the ones that correct only the VAT.
   */
  credited: Array<Tax>,
  /**
   * What's left at each rate.
   */
  left: Array<Tax>,
  /**
   * The numbers of the notes that still count.
   */
  notes: Array<string>,
  /**
   * What the person chose, to show it and to send it again in `SaveNote`. `lines` is what it takes.
   *
   * The draft keeps only those lines. `everything` is what is everything now, so if another note was issued
   * or cancelled since it was saved, it comes back as `lines`. If they don't fit any more, the check says
   * so, and issuing always answers `draft_changed`. To take everything again, choose it again. Lines that
   * take everything also come back as `everything`, because it's the same note.
   *
   * `null` if something else wrote it and this can't say it. Then the screen shows the lines and only lets
   * people issue it or delete it.
   */
  correction: NoteCorrection | null,
};

export type DraftLine = {
  product: Product | null,
  /**
   * `null` for the description of the product.
   */
  description: string | null,
  quantity: Decimal | null,
  /**
   * Without VAT.
   */
  unit_price: Decimal | null,
  discount_percent: Decimal,
  tax_region: string,
  /**
   * One of `VatCategory`, unless something other than the screens wrote it.
   */
  vat_category: string | null,
  vat_percent: Decimal | null,
  exemption_code: string | null,
  /**
   * `null` for the date of the document.
   */
  tax_point_date: Day | null,
  /**
   * The line of the invoice. `null` outside notes, as in the other two.
   */
  corrects: CorrectedLine | null,
  /**
   * Whether the customer gave the units back. Also `null` until someone says it.
   */
  units_returned: boolean | null,
  /**
   * Only in lines that correct just the VAT.
   */
  vat_correction: VatCorrection | null,
};

export type DraftPayment = {
  /**
   * One of `PaymentMechanism`, unless something other than the screens wrote it.
   */
  mechanism: string | null,
  /**
   * `null` for all that is left to pay.
   */
  amount: Decimal | null,
  /**
   * `null` for the date of the document.
   */
  date: Day | null,
};

export type DraftSummary = {
  id: string,
  revision: number,
  /**
   * `null` in the ones from before this was kept.
   */
  created_by: Actor | null,
  changed_by: Actor | null,
  /**
   * Seconds since 1970 (UTC). `null` in the ones from before this was kept, until someone saves them.
   */
  changed_at: number | null,
  series_id: string,
  date: Day | null,
  /**
   * `null` for a final consumer, while nobody chose, or if they only gave the NIF.
   */
  customer_name: string | null,
  /**
   * `null` for a final consumer, while nobody chose, or if it isn't known. In a note, it's always the one of the
   * invoice. With one, and without a name, the screen shows it in the place of the name.
   */
  customer_nif: string | null,
  customer_missing: boolean,
  /**
   * The number of the invoice that a note corrects. If it isn't `null`, this is a note.
   */
  corrects: string | null,
  /**
   * How many.
   */
  lines: number,
};

export type DraftWithholding = {
  /**
   * One of `WithholdingKind`, unless something other than the screens wrote it.
   */
  kind: string | null,
  description: string | null,
  amount: Decimal | null,
};

/**
 * What the screen shows of a note when it asks if it was real.
 */
export type EarlierNote = {
  id: string,
  /**
   * Such as `NC A/3`.
   */
  document_number: string,
  date: Day,
  /**
   * The total, with VAT.
   */
  gross: Decimal,
  /**
   * What someone wrote in it. It can have personal data, so it's only for whoever can see the note.
   */
  reason: string,
  /**
   * What it says that came back. If it's in `undone_notes`, the screen asks if it really didn't.
   */
  returned: Array<ReturnedUnits>,
};

/**
 * What a customer said about receiving documents by email. They have to accept it (Código do IVA, article 36(10), and
 * Decreto-Lei n.º 28/2019, article 12(1)), and the law doesn't say in which way.
 */
export type EmailAnswer = "not_asked"
  | "refused"
  | "word"
  | "writing"
  | "contract";

export type EmailMistake = {
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
};

export type EmailOutcome = "sending"
  | "accepted"
  | "refused"
  | "unknown";

/**
 * Why something didn't go, and who can do something about it.
 */
export type EmailRefusal = {
  because: RefusedBecause,
  /**
   * In Portuguese, for whoever manages the program. It has the codes of the mail server and never its words, which
   * nobody can trust.
   */
  detail: string,
};

/**
 * The equity of the last balance that was approved, against half of the capital.
 */
export type Equity = "above_half"
  | {
  "half_or_less": Decimal
};

export type EraseCustomerEmail = {
  /**
   * Of the change with the address, as in `ListCustomerEmails`.
   */
  revision: number,
  because: ErasedBecause,
};

/**
 * Erases the address of something that was sent.
 */
export type EraseSentAddress = {
  /**
   * Only counts for a mistake. The person knows that it's before `erase_from`, and that nobody will know who got it.
   */
  before_the_day: boolean,
};

export type ErasedAddress = {
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
};

/**
 * An address that proves nothing can't stay forever (RGPD, article 5(1)(e)).
 */
export type ErasedBecause = "never_accepted"
  | "wrong_person";

export type ErasedEmail = {
  because: ErasedBecause,
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
};

/**
 * A whole year, or one of its months. Nobody can leave out anything else (Portaria n.º 302/2016, annex I, 1(c)
 * and 1(i), and Despacho n.º 8632/2014, 2.6.4). A period that isn't over yet goes until today.
 */
export type ExportSaft = {
  year: number,
  /**
   * From 1 to 12, or `null` for the whole year.
   */
  month: number | null,
};

/**
 * A file to save, which isn't JSON: the answer is the file itself, and its name is in
 * `Content-Disposition`. The screens get both.
 */
export type ExportedFile = {
  /**
   * Such as `TESTE-SAFT-599999993-2026-11.xml`, with the NIF of the company. Without a certificate, it
   * always starts by saying that it's only a test.
   */
  file_name: string,
};

/**
 * What is wrong with a field, or odd.
 */
export type FieldCode = "required"
  | "invalid"
  | "too_precise"
  | "too_short"
  | "too_long"
  | "invalid_characters"
  | "not_found"
  | "too_many_lines"
  | "comes_from_invoice"
  | "only_in_notes"
  | "reserved"
  | "taken"
  | "has_documents"
  | "locked_nif"
  | "locked_name"
  | "nif_check_digit"
  | "customer_without_nif"
  | "customer_without_address"
  | "customer_without_name"
  | "name_unless_private"
  | "company_stopped"
  | "no_producer"
  | "series_closed"
  | "series_full"
  | "unsupported_type"
  | "wrong_series"
  | "only_in_credit_notes"
  | "only_in_debit_notes"
  | "other_draft"
  | "date_too_old"
  | "date_before_last"
  | "negative"
  | "out_of_range"
  | "vat_does_not_match_category"
  | "only_without_vat"
  | "not_valid_on_date"
  | "margin_scheme"
  | "depends_on_customer"
  | "too_many_regions"
  | "too_large"
  | "cannot_print"
  | "refused"
  | "future_date"
  | "clock_behind"
  | "unusual_vat_rate"
  | "from_a_copy"
  | "free_line"
  | "repeated_receipt"
  | "same_password"
  | "password_is_login"
  | "invalid_user_code"
  | "invalid_company_nif"
  | "invalid_email"
  | "email_in_use"
  | "email_was_accepted"
  | "invalid_login"
  | "does_not_add_up"
  | "not_in_receipt"
  | "not_an_item"
  | "repeated_document"
  | "nothing_outstanding"
  | "more_than_outstanding"
  | "zero"
  | "not_receivable"
  | "paid_when_issued"
  | "document_cancelled"
  | "other_customer"
  | "cash_vat"
  | "one_document_each"
  | "payment_after_receipt"
  | "payment_in_future"
  | "before_document"
  | "only_in_invoice_receipts"
  | "paid_too_little"
  | "paid_too_much"
  | "nothing_to_pay"
  | "sold_before"
  | "paid_before_sale"
  | "payment_after_document"
  | "paid_earlier"
  | "withheld_and_waived"
  | "may_pay_invoice"
  | "repeated_payment"
  | "large_sale_in_cash"
  | "cash_vat_receipt"
  | "has_receipts"
  | "original_not_recovered"
  | "original_was_printed"
  | "has_notes"
  | "has_later_notes"
  | "has_replacement"
  | "receipts_stay"
  | "invoice_receipt_stays"
  | "replaced"
  | "same_customer"
  | "value_without_units"
  | "debit_notes_of_other"
  | "not_the_last_note"
  | "note_in_future"
  | "sale_stands"
  | "cents_differ"
  | "less_than_invoice"
  | "units_not_returned"
  | "vat_corrected_since"
  | "not_the_same_amount"
  | "debit_notes_stay"
  | "base_moves"
  | "vat_does_not_fit"
  | "not_an_invoice"
  | "invoice_cancelled"
  | "already_credited"
  | "other_vat_scheme"
  | "before_invoice"
  | "return_or_discount"
  | "no_quantity"
  | "changes_nothing"
  | "too_little"
  | "too_much_quantity"
  | "price_too_high"
  | "too_much_value"
  | "too_much_in_total"
  | "only_vat"
  | "same_rate"
  | "other_kind_of_note"
  | "debited_before"
  | "before_other_notes"
  | "vat_in_price"
  | "not_of_this_kind"
  | "not_an_amount"
  | "more_than_capital"
  | "more_than_half_capital"
  | "capital_changed"
  | "repeated_registration"
  | "unknown_registration"
  | "too_many_registrations"
  | "no_mail_server"
  | "company_without_email"
  | "company_email_from_a_copy"
  | "no_customer_record"
  | "customer_without_email"
  | "customer_not_asked"
  | "customer_refused"
  | "email_from_a_copy"
  | "cancelled_is_not_sent"
  | "recovered_is_not_sent"
  | "still_sending"
  | "being_sent"
  | "address_not_confirmed"
  | "not_a_mistake"
  | "too_soon_to_erase"
  | "series_code_characters"
  | "series_code_of_the_at"
  | "series_code_taken"
  | "series_already_open"
  | "may_have_been_used"
  | "only_with_certificate";

/**
 * One thing to correct, or to look at.
 */
export type FieldProblem = {
  code: FieldCode,
  /**
   * Where it is, as in RFC 6901: `/lines/1/quantity`. In RFC 9457 it starts with `#`. Here it
   * doesn't. What comes from a record has the name of the record first: `/lines/1/product/unit`.
   */
  pointer: string,
  /**
   * As people count them, from 1. In a receipt and in the draft of a sale it can also be of the payments or of the withholdings,
   * and `field` says which. `null` outside these lists.
   */
  line: number | null,
  /**
   * Such as `quantity` or `product.unit`, and in a note `change.less.by`. Outside the lines, it starts with
   * the list:
   * `payments.date`. `null` if it's about the whole line or the whole request.
   */
  field: string | null,
  /**
   * What `detail` mentions, to write it in another language: the least number of characters in
   * `too_short`, the first day in `date_before_last`, the characters in `cannot_print`, the sum of the
   * lines in `does_not_add_up`, what is outstanding in `more_than_outstanding`, how much in `base_moves`,
   * `vat_does_not_fit`, `cents_differ`, `less_than_invoice`, `paid_too_little` and `paid_too_much`, which document it is in `may_pay_invoice` and `repeated_payment`, the rates in `vat_corrected_since`, the number of the other invoice in `replaced` and `has_replacement`, the
   * numbers of the notes in `debit_notes_stay` and `debit_notes_of_other`, what would go in the field in
   * `unusual_vat_rate` and the date of the document in `before_document` and `note_in_future`. In `locked_nif` and `locked_name`, the
   * characters that the PDF can't write, if any: the text doesn't say them.
   */
  value: string | null,
  /**
   * In Portuguese.
   */
  detail: string,
};

/**
 * Customers or products, one page at a time.
 */
export type Found<T> = {
  items: Array<T>,
  /**
   * As in `Page`.
   */
  next: string | null,
  /**
   * Nothing has what was written, and these only look like it, as if there was a mistake in it. The nearest
   * comes first, and there are 10 at the most. The screen has to say so, and never chooses one by itself.
   */
  approximate: boolean,
};

/**
 * What whoever installed the program says of it.
 */
export type Installation = {
  /**
   * `null` if nobody wrote one. Then the screens only say whoever runs the program.
   */
  contact: Contact | null,
};

/**
 * One that nobody accepted. It doesn't have the code: nobody can read it again.
 */
export type Invitation = {
  id: string,
  user_code: string,
  name: string,
  role: Role,
  /**
   * Seconds since 1970 (UTC). After this the code doesn't work, and the invitation stays here for some time, so
   * that someone sees that it wasn't accepted.
   */
  ends_at: number,
};

export type InvitePerson = {
  /**
   * Up to 30 letters without accents, digits and `._@-`. It goes in every document that the person issues, and
   * never changes. Whoever comes back to the company needs another one here, and still keeps the one they had.
   */
  user_code: string,
  name: string,
  /**
   * `reader` for an accountant (docs/contrato.md).
   */
  role: Role,
};

/**
 * What an invoice would have if the note was issued now, with what was received and with the notes that still count.
 * It's the same that anyone reads after issuing it. `fingerprint` doesn't change with what someone receives in the
 * meantime, so then this can be another.
 */
export type InvoiceAfter = {
  /**
   * The invoice less its credit notes, plus its debit notes. What was received doesn't change it.
   */
  total: Decimal,
  /**
   * Of the invoice, as `Document` will say it. The same for `to_return`. One of them is always zero.
   */
  outstanding: Decimal,
  /**
   * With what the notes before this one left to give back, and with the tax in `withheld`.
   */
  to_return: Decimal,
  /**
   * As in `Document`: the tax that the customer withheld, which whoever sold never received. The note doesn't change it.
   */
  withheld: Decimal | null,
  /**
   * What is still to be received in all of its debit notes. Each one is received by itself, and isn't in
   * `outstanding`.
   */
  outstanding_in_debit_notes: Decimal,
};

export type IssueDraft = {
  /**
   * Of the draft that the person saw.
   */
  fingerprint: string,
  /**
   * The warnings that the person saw and accepted.
   */
  confirmed: Array<Warning>,
};

export type IssueReplacement = {
  content: ReplacementContent,
  /**
   * Of what the person saw.
   */
  fingerprint: string,
  /**
   * The warnings that the person saw and accepted.
   */
  confirmed: Array<Warning>,
};

export type IssuedReplacement = {
  /**
   * Of the new invoice, the one that the screen chose.
   */
  id: string,
  /**
   * To send to the customer of the wrong invoice.
   */
  note: Document,
  /**
   * To send to the right customer.
   */
  invoice: Document,
};

/**
 * As in `VatCategory`, and `none` for the products that nobody knows, sold or not.
 */
export type KnownVat = "NOR"
  | "INT"
  | "RED"
  | "ISE"
  | "NS"
  | "none";

/**
 * The last sale of a product to a customer that still stands. If a note corrected its VAT, this is the right one.
 */
export type LastSale = {
  document: DocumentReference,
  date: Day,
  quantity: Decimal,
  /**
   * The one of the invoice. If the product has another one now, its price isn't proposed.
   */
  unit: string,
  /**
   * Before the discount.
   */
  unit_price: Decimal,
  /**
   * The screen can offer to apply it too, and never does it by itself.
   */
  discount_percent: Decimal,
  tax_region: string,
  vat_category: VatCategory,
  vat_percent: Decimal,
  exemption_code: string | null,
};

/**
 * What a line shows for its amount, already rounded: the same in the check of a draft, in the document and in
 * its PDF. The screen writes it with the decimal places that come, which can change, and never adds them up.
 */
export type LineAmounts = {
  /**
   * Without VAT, and with the discount. `null` while it can't be calculated, and in a line that corrects just
   * the VAT, because the price doesn't change.
   */
  net: Decimal | null,
  /**
   * Only in a line that corrects just the VAT: how much it corrects. It's never negative. The type of the
   * note says which way it goes. If the two are `null`, the line has something wrong.
   */
  corrected_vat: Decimal | null,
};

/**
 * What a new line with a product probably has. Nothing is saved.
 *
 * Each list is empty if nobody knows, and then the screen can offer to save in the record what someone writes.
 * With one, the screen fills it in and says where it comes from. With two, the record changed after the last sale
 * and says something else: the screen fills in none, and asks. The next sale answers it for the ones after it.
 */
export type LineProposal = {
  /**
   * The one of the document, which decides if a reason for not having VAT still applies.
   */
  date: Day,
  /**
   * The day that the rate is for.
   */
  tax_point_date: Day,
  /**
   * The last sale comes first.
   */
  price_options: Array<ProposedPrice>,
  /**
   * The same. Without VAT, the screen says why and asks to confirm that it still applies.
   */
  vat_options: Array<ProposedVat>,
  /**
   * The reason that would be there, if it doesn't apply on that date. `null` if the proposal is the same without it.
   */
  ended_exemption: string | null,
  usual: UsualTerms,
};

/**
 * What goes in the address to list something.
 */
export type List = {
  /**
   * The `next` of the page before.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * What goes in the address to list documents.
 */
export type ListDocuments = {
  /**
   * Only the ones of this customer.
   */
  customer_id: string | null,
  /**
   * The `next` of the page before.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * What goes in the address to list what is outstanding.
 */
export type ListOutstanding = {
  /**
   * Only the ones of this customer. Without it, the ones of everybody, which is the only way to find
   * the ones of final consumers.
   */
  customer_id: string | null,
  /**
   * Without it, `outstanding`.
   */
  filter: OutstandingFilter | null,
  /**
   * The `next` of the page before.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * What goes in the address to list products.
 */
export type ListProducts = {
  /**
   * As in `Search`. The names that look like it only come if no product has the words, whatever its VAT.
   */
  q: string | null,
  /**
   * Only the ones that have this VAT now, as in `ListedProduct`.
   */
  vat_category: KnownVat | null,
  /**
   * The `next` of the page before, which has the same `q` and `vat_category`.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * What goes in the address to list receipts.
 */
export type ListReceipts = {
  /**
   * Only the ones of this customer.
   */
  customer_id: string | null,
  /**
   * Only the ones that settle something of this document, such as the ones to cancel before it.
   */
  document_id: string | null,
  /**
   * The `next` of the page before.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * A product in a list.
 */
export type ListedProduct = {
  id: string,
  code: string,
  kind: ProductKind,
  description: string,
  unit: string,
  /**
   * What the record says, which can be nothing.
   */
  usual: UsualTerms,
  price: CurrentPrice | null,
  vat: CurrentVat | null,
};

export type Membership = {
  /**
   * `SourceID` in SAF-T.
   */
  user_code: string,
  role: Role,
};

/**
 * A code to hand over. It's only here, so the screen shows it until someone says that they have it.
 */
export type NewCode = {
  code: NewSecret,
  /**
   * Seconds since 1970 (UTC).
   */
  ends_at: number,
};

/**
 * The cookie changed, so the entry from before doesn't work any more.
 */
export type NewEntry = {
  /**
   * As in `Session`.
   */
  entry: string,
};

/**
 * Something that was saved. Only this, so that nothing can fail after saving it.
 */
export type NewRevision = {
  /**
   * To send the next time.
   */
  revision: number,
};

/**
 * A code that was just made. Only the answer to whoever asked for it has it, and nobody can read it again. As
 * with a [`Secret`], it never shows in a log.
 */
export type NewSecret = string;

/**
 * The screen shows the address in full, beside the name of the customer. Nobody writes it here: it comes from the record.
 */
export type NextEmail = {
  to: string,
  /**
   * It's a training document, so `to` is the email of the company and never the one of the customer. The button says that
   * it sends a test, and where to. Everything else is asked for as if it were going to the customer. The server decides
   * it, and no request can say otherwise.
   */
  is_test: boolean,
  /**
   * Of the email of the customer, as in `CustomerEmail`.
   */
  revision: number,
  /**
   * Nothing was ever sent to this customer at this address, or someone said since then that it was a mistake. So whoever
   * sends it has to say that it's right. The only thing here that isn't in the fingerprint.
   */
  is_new_address: boolean,
  /**
   * Whether the PDF would be the original. If not, it says that it's a second copy.
   */
  is_original: boolean,
  /**
   * What the customer sees as the sender: the name of the company, with the address of whoever runs the program. It isn't
   * the one of the company, or the mail server of the customer could take it for someone pretending to be it.
   */
  from_name: string,
  from: string,
  /**
   * Where the answers go: the email of the company.
   */
  reply_to: string,
  subject: string,
  /**
   * As the customer reads it. The PDF goes with it.
   */
  text: string,
};

/**
 * How a line changes.
 *
 * In `less` and `more`, it's by how much each unit changes, and not the right price: after another correction,
 * the server couldn't tell which price it was. People think of the right price, so the screen asks for that
 * one and sends the difference to `unit_price_now` of `getCorrectable`, for all the units that are left, without
 * the ones that the same note takes back. It works it out with whole numbers, or with a library of decimals, and
 * never with a `number` that has a fraction.
 */
export type NoteChange = {
  "returned": NoteReturn
}
  | {
  "less": NoteDifference
}
  | {
  "more": NoteDifference
};

/**
 * What a note corrects. The screen starts from `getCorrectable`.
 */
export type NoteCorrection = {
  "everything": NoteEverything
}
  | {
  "lines": Array<NoteLine>
}
  | {
  "vat": NoteVat
};

export type NoteDifference = {
  /**
   * Without VAT, and never negative. `null` while nobody said it.
   */
  by: Decimal | null,
};

/**
 * It leaves the invoice at zero, because it takes the cents that the notes before it rounded away. Only in an
 * invoice with a thousand lines or so, each with hundreds of thousands of units, can some cents stay.
 *
 * When someone returns the last units of an invoice, suggest this instead of one more note with lines: nobody has
 * to write how many are left.
 */
export type NoteEverything = {
  /**
   * Whether the customer gave the units back. If not, only the price goes away. `null` while nobody said it,
   * and then it isn't issued.
   */
  units_returned: boolean | null,
};

export type NoteLine = {
  /**
   * Of the invoice, from 1.
   */
  line_number: number,
  change: NoteChange,
  /**
   * In how many units. `null` while nobody said it.
   */
  units: Decimal | null,
  /**
   * `null` for the one in the invoice.
   */
  description: string | null,
  /**
   * `null` for the date of the note.
   */
  tax_point_date: Day | null,
};

export type NoteReturn = {
  /**
   * What each unit is worth, without VAT. `null` for the price of the invoice or, if other notes already took
   * part of it, for what is left. The server fills it in, so what is read later can have a value here: it's
   * the one that was right then.
   */
  unit_value: Decimal | null,
};

export type NoteVat = {
  /**
   * At least one. The draft only keeps the lines, so without them it couldn't say that it was this.
   */
  lines: Array<NoteVatLine>,
  /**
   * Only for a debit note to a final consumer, who already paid the VAT inside the price
   * (Ofício-Circulado n.º 25131/2026, points 59 to 61): someone says that the price was agreed or announced
   * without it.
   */
  price_without_vat: boolean,
};

/**
 * The rate that a line should have had. The server works out the VAT of everything that is left of it.
 */
export type NoteVatLine = {
  /**
   * Of the invoice, from 1.
   */
  line_number: number,
  vat_category: VatCategory | null,
  vat_percent: Decimal | null,
  /**
   * Such as `M07`, if it should have had no VAT.
   */
  exemption_code: string | null,
  /**
   * `null` for the one in the invoice.
   */
  description: string | null,
  /**
   * `null` for the date of the note.
   */
  tax_point_date: Day | null,
};

/**
 * The company of a branch, in its country. The address of the branch is the one in [`Company`].
 */
export type Origin = {
  /**
   * As it's written there, such as `S.L.`
   */
  kind: string,
  /**
   * The address of the head office, in one line, up to 200 characters.
   */
  seat: string,
  registry: string,
  number: string,
};

/**
 * An invoice or a debit note with something to receive or to give back. Cancelled ones aren't here, and
 * cancelled notes and receipts don't count.
 */
export type OutstandingDocument = {
  id: string,
  kind: DocumentKind,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  date: Day,
  /**
   * `null` for a final consumer.
   */
  customer_id: string | null,
  /**
   * `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
   */
  customer_name: string | null,
  customer_nif: string,
  /**
   * The invoice, in a debit note. It may not be in this list: it can be paid, or have something to return.
   */
  corrects: DocumentReference | null,
  /**
   * It's in the cash accounting scheme, whose receipts aren't supported yet.
   */
  cash_vat: boolean,
  /**
   * With VAT, as in the others.
   */
  total: Decimal,
  /**
   * What the credit notes took from it.
   */
  credited: Decimal,
  /**
   * What the receipts settled: what was received, and what was withheld.
   */
  settled: Decimal,
  /**
   * What a receipt can still have. Never below zero.
   */
  outstanding: Decimal,
  /**
   * What the credit notes and the receipts have above the total. An invoice that was paid can have a
   * credit note afterwards. The program doesn't keep what was given back, so the customer may already
   * have it, and the screen says so.
   */
  to_return: Decimal,
};

/**
 * Which documents to list. The two are never together, because one is money to ask for and the other is
 * money to give back.
 */
export type OutstandingFilter = "outstanding"
  | "to_return";

/**
 * Part of a list. It doesn't say how many there are, because counting reads all of them.
 */
export type Page<T> = {
  items: Array<T>,
  /**
   * Goes in `after` to get the next page. What it has inside can change. `null` in the last page.
   */
  next: string | null,
};

/**
 * What some companies and some trades have to say in what they write (docs/contrato.md). What isn't for this kind of company
 * is `null`, and so is what nobody answered yet. No document has it yet.
 */
export type Particulars = {
  /**
   * `null` only until the first answer.
   */
  kind: CompanyKind | null,
  /**
   * The office where it's registered, such as `Porto`. The number there is the NIF. Someone who works in their own name
   * can also have one.
   */
  registry: string | null,
  /**
   * In euros. Only of `limited_by_quotas`, `limited_by_shares`, `partnership_by_shares` and, if they want, `cooperative`.
   */
  capital: Decimal | null,
  /**
   * How much of the capital the partners already paid. `null` if it's all of it.
   */
  paid_in: Decimal | null,
  /**
   * Only of the first three. `null` while nobody knows.
   */
  equity: Equity | null,
  /**
   * Never of `sole_trader` or `other_entity`.
   */
  in_liquidation: boolean,
  /**
   * Only of a branch.
   */
  origin: Origin | null,
  /**
   * `null` while nobody answers. An empty list says that there are none, and 50 is the most.
   */
  registrations: Array<Registration> | null,
};

export type Payment = {
  mechanism: PaymentMechanism,
  amount: Decimal,
  /**
   * When it was paid.
   */
  date: Day,
};

/**
 * `PaymentMechanism` in SAF-T (Portaria n.º 302/2016, annex I, 4.4.4.10.1):
 * - `CC` credit card, `CD` debit card, `CH` bank cheque, `CI` international documentary credit;
 * - `CO` gift cheque or card, `CS` offset of balances in a current account;
 * - `DE` electronic money, such as in loyalty cards, `LC` bill of exchange;
 * - `MB` payment references for Multibanco, `NU` cash, `PR` exchange of goods;
 * - `TB` bank transfer or authorized direct debit;
 * - `TR` titles of extra-salary compensation, such as meal vouchers;
 * - `OU` others.
 */
export type PaymentMechanism = "CC"
  | "CD"
  | "CH"
  | "CI"
  | "CO"
  | "CS"
  | "DE"
  | "LC"
  | "MB"
  | "NU"
  | "OU"
  | "PR"
  | "TB"
  | "TR";

/**
 * Everyone who works or worked in the company, and the invitations that nobody accepted yet. Each list is by
 * user code.
 */
export type People = {
  items: Array<Person>,
  invitations: Array<Invitation>,
};

/**
 * Someone who accepted an invitation. It never has the name that they sign in with: only they need it.
 */
export type Person = {
  id: string,
  /**
   * To send when changing or removing them.
   */
  revision: number,
  /**
   * `SourceID` in SAF-T. It never changes, and nobody else can have it (Despacho n.º 8632/2014, 3.3.6). The one
   * of whoever is asking is in the session.
   */
  user_code: string,
  name: string,
  role: Role,
  /**
   * They still have a user code, and nothing else.
   */
  has_left: boolean,
  /**
   * `false` for whoever left, for whoever has to use a code first, and for whoever never chose a name to sign
   * in with. The last administrator who can has to stay.
   */
  can_sign_in: boolean,
  /**
   * When they came into the company, in seconds since 1970 (UTC), so that someone new stands out. It isn't when
   * they last signed in. For whoever left and came back, it's the last time. `null` for whoever comes from before
   * there were names to sign in with.
   */
  joined_at: number | null,
  /**
   * The `user_code` of whoever invited them. `null` if it was whoever runs the installation, or if nobody knows: who
   * comes back is invited with another user code and keeps the first one.
   */
  invited_by: string | null,
};

/**
 * A PDF to give to the customer.
 */
export type PrintedDocument = {
  /**
   * In base64.
   */
  pdf: string,
  /**
   * Only the first one that is asked for. The law wants a second copy to say that it isn't the
   * original (Despacho n.º 8632/2014, 2.2.15). Taking every other download for a second copy is
   * our choice (docs/duvidas-at.md, 6.12).
   */
  is_original: boolean,
  /**
   * Such as `FT-A-1.pdf`, without anything about the customer.
   */
  file_name: string,
};

/**
 * The body of every answer that isn't a success, as `application/problem+json` (RFC 9457).
 *
 * `code` tells what happened, so there is no `type`. Without one, the RFC wants the name of the
 * HTTP status in `title`, which says nothing to people, so there is no `title` either.
 */
export type Problem = {
  status: number,
  code: Code,
  /**
   * In Portuguese, to show to people.
   */
  detail: string,
  /**
   * What to correct or, in `needs_confirmation`, the text of each one in `to_confirm`.
   */
  errors: Array<FieldProblem>,
  /**
   * The ones that someone still has to confirm.
   */
  to_confirm: Array<Warning>,
  /**
   * Seconds. The same as in `Retry-After`.
   */
  retry_after: number | null,
  /**
   * To find what happened in the log of the server.
   */
  support_id: string | null,
};

export type ProducerOf = "packaging"
  | "electrical_equipment"
  | "batteries"
  | "tyres"
  | "oils"
  | "vehicles"
  | "fishing_gear"
  | "tobacco"
  | "plastic_cups"
  | "wet_wipes"
  | "balloons"
  | "furniture"
  | "self_care";

export type Product = {
  id: string,
  code: string,
  kind: ProductKind,
  description: string,
  unit: string,
};

export type ProductCount = {
  vat_category: KnownVat,
  products: number,
};

/**
 * How many products of a search have each VAT now.
 */
export type ProductCounts = {
  /**
   * Always in the order of `KnownVat`, without the ones that no product has.
   */
  items: Array<ProductCount>,
};

/**
 * `ProductType` in SAF-T.
 */
export type ProductKind = "P"
  | "S"
  | "O"
  | "E"
  | "I";

/**
 * Where a proposal comes from.
 */
export type ProposalSource = "last_sale"
  | "record";

/**
 * What goes in the address to ask what a line probably has.
 */
export type ProposeLine = {
  /**
   * `null` for a final consumer, or if nobody chose one yet.
   */
  customer_id: string | null,
  /**
   * The one of the draft. `null` for today, where the company is.
   */
  date: Day | null,
  /**
   * The one of the line, which decides the rate. `null` for the date of the document.
   */
  tax_point_date: Day | null,
};

export type ProposedPrice = {
  source: ProposalSource,
  /**
   * Without VAT.
   */
  unit_price: Decimal,
  /**
   * `null` if it's from the record.
   */
  sale: LastSale | null,
  /**
   * The day when the record stopped saying another price. `null` if it never said another, because nobody keeps
   * when it was first filled in, and `null` if it's from a sale.
   */
  changed_on: Day | null,
};

export type ProposedVat = {
  source: ProposalSource,
  /**
   * `PT`, `PT-AC`, `PT-MA` or the code of another country.
   */
  tax_region: string,
  vat_category: VatCategory,
  /**
   * The one of the day. `null` for another country, whose rates the program doesn't have.
   */
  vat_percent: Decimal | null,
  exemption_code: string | null,
  /**
   * What the document would say.
   */
  exemption_mention: string | null,
  /**
   * Can be a newer one than the one of the price. `null` if it's from the record.
   */
  sale: LastSale | null,
  /**
   * As in a price. Each of the two has its own day.
   */
  changed_on: Day | null,
};

/**
 * A receipt as it was issued, outside the cash accounting scheme (`RG` in SAF-T).
 */
export type Receipt = {
  /**
   * The one that the screen chose.
   */
  id: string,
  series_id: string,
  /**
   * Such as `RG A/1`.
   */
  document_number: string,
  atcud: string,
  date: Day,
  /**
   * Local time, as `YYYY-MM-DDThh:mm:ss`.
   */
  system_entry_date: string,
  user_code: string,
  training: boolean,
  customer: DocumentCustomer,
  lines: Array<ReceiptLine>,
  payments: Array<Payment>,
  withholdings: Array<Withholding>,
  /**
   * The receipt says that there was no withholding, as in `ReceiptContent`.
   */
  waives_withholding: boolean,
  totals: ReceiptTotals,
  /**
   * `null` if it still counts. Whoever shows a cancelled one has to say so.
   */
  cancellation: Cancellation | null,
  /**
   * The original already left, as a PDF or by email, so the next one won't be the original.
   */
  original_printed: boolean,
};

/**
 * What would happen if the receipt was issued now. Nothing is saved.
 */
export type ReceiptCheck = {
  /**
   * Of what was outstanding in each document, and of the receipts and notes that count for it. Issuing takes it
   * in `seen`, or two people could write down the same money. It doesn't have the date nor the amounts of the request.
   */
  fingerprint: string,
  /**
   * The date the receipt would have. `null` while the one in the request isn't valid, and then
   * `problems` says it.
   */
  date: Day | null,
  /**
   * Everything that keeps it from being issued.
   */
  problems: Array<FieldProblem>,
  /**
   * What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
   */
  warnings: Array<FieldProblem>,
  /**
   * The ones that whoever issues has to confirm.
   */
  to_confirm: Array<Warning>,
  /**
   * The ones of the request, in the same order.
   */
  lines: Array<ReceiptCheckLine>,
  /**
   * `null` while they can't be calculated.
   */
  totals: ReceiptTotals | null,
};

export type ReceiptCheckLine = {
  document_id: string,
  /**
   * What was received and what was withheld. `null` while it can't be calculated.
   */
  settled: Decimal | null,
  /**
   * What would still be outstanding after this receipt. Never below zero. `null` while it can't be calculated,
   * also if the line has more than there is.
   */
  outstanding_after: Decimal | null,
};

/**
 * What someone writes in a receipt, to check it and to issue it. There are no drafts of receipts.
 *
 * The server adds up what each document settles: what was received, and what the customer withheld. All the
 * documents are of the same customer.
 */
export type ReceiptContent = {
  series_id: string,
  /**
   * `null` for today, but only to check. Issuing needs the one that `ReceiptCheck` showed, because midnight can
   * come in between, and nobody issues a receipt with a day that they didn't see.
   */
  date: Day | null,
  lines: Array<ReceiptContentLine>,
  /**
   * They add up to what was received in the lines. Empty if it's only for what was withheld, such as when someone
   * forgot it in the last receipt.
   */
  payments: Array<ReceiptContentPayment>,
  withholdings: Array<Withholding>,
  /**
   * The person makes use of the waiver of the Código do IRS, article 101-B(1)(a) or (b): who expects to
   * earn little in the year, except in commissions for brokering contracts, and the reimbursement of
   * expenses. The receipt has to say so, with the
   * words of article 101-B(2): "Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS."
   *
   * It can come together with withholdings, for the rest of what was received. When the tax to withhold
   * is below 25 euros, whatever the receipt adds up to, nobody withholds it and the receipt says nothing
   * (101-B(1)(d)). The program doesn't work out the tax, so the screen can't know when not to ask.
   */
  waives_withholding: boolean,
  /**
   * The `fingerprint` of the `ReceiptCheck` that the person saw. `null` only to check, which doesn't look at it.
   */
  seen: string | null,
  /**
   * The warnings that the person saw and accepted. Checking doesn't look at them.
   */
  confirmed: Array<Warning>,
};

/**
 * What came in for an invoice or a debit note.
 */
export type ReceiptContentLine = {
  document_id: string,
  /**
   * With the VAT, and without what the customer withheld. Zero if it's only for what was withheld. The two
   * together are never more than what is outstanding.
   */
  received: Decimal,
};

export type ReceiptContentPayment = {
  mechanism: PaymentMechanism,
  /**
   * `null` for all that was received, but only to check, and only if it's the only payment. Issuing needs what
   * `totals.received` showed.
   */
  amount: Decimal | null,
  /**
   * When it was paid.
   */
  date: Day,
};

export type ReceiptLine = {
  document_id: string,
  kind: DocumentKind,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  /**
   * Of the document that was settled.
   */
  document_date: Day,
  /**
   * With the VAT and with what was withheld.
   */
  amount: Decimal,
};

export type ReceiptSummary = {
  id: string,
  series_id: string,
  /**
   * Such as `RG A/1`.
   */
  document_number: string,
  date: Day,
  /**
   * Seconds since 1970 (UTC). `null` if someone put something that isn't a time in the database.
   */
  saved_at: number | null,
  /**
   * `null` for a final consumer.
   */
  customer_id: string | null,
  /**
   * `null` if they only gave the NIF, and then the screen shows that one: "NIF 123 456 789".
   */
  customer_name: string | null,
  customer_nif: string,
  totals: ReceiptTotals,
  /**
   * With `document_id`, how much of the receipt is of that document. It can settle several. `null` without it.
   */
  of_document: Decimal | null,
  /**
   * Whoever shows it has to say so.
   */
  is_cancelled: boolean,
};

export type ReceiptTotals = {
  /**
   * What was settled: the sum of the lines.
   */
  total: Decimal,
  /**
   * The sum of the payments.
   */
  received: Decimal,
  /**
   * The sum of the withholdings.
   */
  withheld: Decimal,
};

/**
 * Without a session. What comes after a code is used can't fail, or someone would be
 * told to try again with a code that doesn't work any more.
 */
export type RedeemCode = {
  "action": "join",
  code: Secret,
  login: string,
  password: Secret,
}
  | {
  "action": "recover",
  code: Secret,
  password: Secret,
};

/**
 * A code that was used. Whoever joined or recovered the access signs in next, with this name.
 */
export type RedeemedCode = {
  login: string,
};

export type RefusedBecause = "address"
  | "later"
  | "message"
  | "installation";

/**
 * A number that the law wants to see next to who does some trade.
 */
export type Registration = {
  activity: Activity,
  number: string,
};

/**
 * The invoice that was wrong.
 */
export type ReplacedInvoice = {
  id: string,
  /**
   * Such as `FT A/1`.
   */
  document_number: string,
  date: Day,
};

/**
 * What would be issued now. Nothing is saved.
 */
export type ReplacementCheck = {
  /**
   * Of the two documents that would be issued. It changes with the invoice, its notes, the record of the
   * customer and the day.
   */
  fingerprint: string,
  /**
   * Of both documents. It's always today, and each line keeps its own date of delivery.
   */
  date: Day,
  /**
   * Everything that keeps them from being issued.
   */
  problems: Array<FieldProblem>,
  /**
   * What is allowed, but may be a mistake. The ones to confirm are here too, with their place.
   */
  warnings: Array<FieldProblem>,
  /**
   * The ones that whoever issues has to confirm.
   */
  to_confirm: Array<Warning>,
  /**
   * The credit notes over the wrong invoice before the one that took the rest, from the first to the last. They may
   * have been real, or may have only undone the invoice.
   */
  earlier_notes: Array<EarlierNote>,
  /**
   * The customer of the new invoice, as it would be printed. Show this one before issuing, and not the one of the
   * search: the record can have changed since then. If it changes after this, issuing says `replacement_changed`.
   * `null` while nobody chose one, or if there is no such record.
   */
  customer: DocumentCustomer | null,
  /**
   * The customer of the credit note, which is the one of the wrong invoice, as it was printed. `null` if there is no
   * invoice to replace.
   */
  wrong_customer: DocumentCustomer | null,
  /**
   * Of the new invoice, copied from the wrong one, with the units that didn't come back. Empty while they can't be
   * worked out.
   */
  lines: Array<ReplacementLine>,
  /**
   * Of the credit note, also when it was already issued. `null` while they can't be calculated.
   */
  note: Totals | null,
  /**
   * Of the new invoice. They are the ones of the note, except for `cents_differ`.
   */
  invoice: Totals | null,
};

/**
 * The new invoice has the same lines, with the same date of delivery, for the right customer. Only the customer
 * changes: a wrong date or description still can't be corrected here, and the screen says so.
 *
 * This way is only for when the customer kept the original, so it can't be cancelled. The AT accepts it for
 * now, until Directive (EU) 2025/516 is in place, and says no date (Ofício-Circulado n.º 25131/2026, points 65
 * and 66).
 */
export type ReplacementContent = {
  /**
   * The one that is wrong.
   */
  invoice_id: string,
  /**
   * Of the new invoice. The screen suggests the one of the wrong invoice, if it's still open.
   */
  series_id: string,
  /**
   * The right one.
   */
  customer: CustomerChoice,
  note: ReplacementNote,
  /**
   * The ones of `earlier_notes` that only undid the wrong invoice. The sale is what it was before them. The program can't
   * know, so the screen asks about each one. The others were a return or a lower price.
   */
  undone_notes: Array<string>,
};

export type ReplacementLine = {
  description: string,
  unit: string,
  quantity: Decimal,
  /**
   * Without VAT.
   */
  unit_price: Decimal,
  discount_percent: Decimal,
  tax_region: string,
  vat_category: VatCategory,
  vat_percent: Decimal,
  exemption_code: string | null,
  /**
   * When the goods were delivered or the service was done, as in the wrong invoice. The new one has to say it
   * (point 66).
   */
  tax_point_date: Day,
  /**
   * As in `LineAmounts`.
   */
  net: Decimal,
};

export type ReplacementNewNote = {
  /**
   * The screen chooses it, as it chooses the one of the new invoice, and never changes it.
   */
  id: string,
  series_id: string,
  /**
   * Up to 50 characters, such as "Faltava o NIF do cliente". The customer reads it.
   */
  reason: string,
};

/**
 * The credit note for everything that is left of the wrong invoice. It always comes first (point 65). The AT only speaks
 * of one note for the whole invoice, and that several can do it between them is our reading.
 */
export type ReplacementNote = {
  "new": ReplacementNewNote
}
  | {
  "issued": string
};

export type ReturnedUnits = {
  description: string,
  unit: string,
  quantity: Decimal,
};

/**
 * What an administrator says after looking at the rates in the records of the products.
 */
export type ReviewRates = {
  /**
   * The one that the page said, in `rates_to_review`, and not the one of today.
   */
  year: number,
};

export type Role = "admin"
  | "member"
  | "reader";

export type SaveCustomer = {
  /**
   * `null` for the server to choose one. In a customer that exists, it stays the same.
   */
  code: string | null,
  /**
   * Without the country. `null` if it isn't known.
   */
  nif: string | null,
  /**
   * `null` if they only gave the NIF. Only with `is_taxable_person` as `false`: for a company, or while nobody
   * knows, the name is `required`, as it is without a NIF.
   */
  name: string | null,
  /**
   * `null` if it isn't known, as in the other three.
   */
  address: string | null,
  city: string | null,
  postal_code: string | null,
  /**
   * Two letters, such as `PT`.
   */
  country: string | null,
  /**
   * Whether they are a taxable person for VAT. `null` if nobody knows, and never for something that
   * the screen didn't show: that would erase it.
   */
  is_taxable_person: boolean | null,
};

export type SaveCustomerEmail = {
  /**
   * Only one. `null` to take it away, and then `answer` is `null` too.
   */
  email: string | null,
  /**
   * `required` with an address. The screen never fills in an acceptance by itself: with another address, it goes back
   * to `not_asked`.
   */
  answer: EmailAnswer | null,
};

/**
 * Someone may still be writing it, so most of it can be `null`. Only an invoice: credit and debit
 * notes have `SaveNote`, and none of the two writes over the other.
 */
export type SaveDraft = {
  series_id: string,
  /**
   * `null` for the day in which it's issued.
   */
  date: Day | null,
  customer: CustomerChoice,
  lines: Array<SaveDraftLine>,
  /**
   * What was already received. An invoice-receipt (`FR`) needs all of it, and nothing else can be issued with it. The
   * draft of an invoice also keeps it, because whether everything was paid is the last thing that the screen asks,
   * and then only `series_id` changes. Before issuing an invoice, the screen takes it out of the draft, and starts the
   * receipt with it afterwards.
   */
  payments: Array<SaveDraftPayment>,
  withholdings: Array<SaveDraftWithholding>,
  /**
   * As in `ReceiptContent`.
   */
  waives_withholding: boolean,
};

export type SaveDraftLine = {
  product_id: string | null,
  /**
   * `null` for the description of the product.
   */
  description: string | null,
  quantity: Decimal | null,
  /**
   * Without VAT.
   */
  unit_price: Decimal | null,
  discount_percent: Decimal,
  /**
   * `PT`, `PT-AC`, `PT-MA` or the code of another country.
   */
  tax_region: string,
  vat_category: VatCategory | null,
  vat_percent: Decimal | null,
  /**
   * Such as `M07`.
   */
  exemption_code: string | null,
  /**
   * `null` for the date of the document.
   */
  tax_point_date: Day | null,
};

export type SaveDraftPayment = {
  /**
   * `null` while nobody chose.
   */
  mechanism: PaymentMechanism | null,
  /**
   * `null` for all that is left to pay, without what the customer withheld, and only if it's the only payment.
   */
  amount: Decimal | null,
  /**
   * When it was paid, which has to be the day of the sale in every line. `null` for the date of the document.
   */
  date: Day | null,
};

/**
 * As [`Withholding`], but it's always of this document.
 */
export type SaveDraftWithholding = {
  kind: WithholdingKind | null,
  description: string | null,
  amount: Decimal | null,
};

/**
 * A credit or debit note over one invoice, which someone may still be writing. It says what changes, and
 * everything else comes from the invoice: the customer, the products, the prices and the rates. Nobody copies
 * a value.
 */
export type SaveNote = {
  /**
   * `NC` for `everything`, `returned` and `less`. `ND` for `more`. For `vat`, `NC` if the rate goes down and
   * `ND` if it goes up. Another one is refused.
   */
  series_id: string,
  /**
   * `null` for the day in which it's issued.
   */
  date: Day | null,
  invoice_id: string,
  /**
   * Up to 50 characters. The Código do IVA doesn't ask for it: article 36(6) wants the reference to the
   * invoice and what changes in it. SAF-T does (Portaria n.º 302/2016, annex I, 4.1.4.19.10.2), but
   * not as one of the mandatory fields: issuing nothing without one is our choice. `null` while nobody wrote it.
   */
  reason: string | null,
  correction: NoteCorrection,
};

export type SaveProduct = {
  /**
   * `null` for the server to choose one. In a product that exists, it stays the same.
   */
  code: string | null,
  kind: ProductKind,
  description: string,
  unit: string,
  /**
   * `null` to leave them as they are, for a screen that doesn't show them. To erase them, each one is `null`.
   */
  usual: UsualTerms | null,
};

/**
 * The record of a customer.
 */
export type SavedCustomer = {
  customer: Customer,
  /**
   * To send when saving it. It goes up when someone changes something, and not when a document locks part of
   * the record.
   */
  revision: number,
  /**
   * The first document locks part of the record. The code never changes again. The NIF can only be
   * added, if there was none or it was `999999990` (Despacho n.º 8632/2014, 3.3.3). The name can't
   * change while there is no NIF, and can from the moment one is added (3.3.4).
   */
  has_documents: boolean,
  /**
   * What may be a mistake. After the first document it can be too late to correct it.
   */
  warnings: Array<FieldProblem>,
};

/**
 * What saving a draft gives back. To show what comes from the records, read it or check it.
 */
export type SavedDraft = {
  id: string,
  /**
   * To send the next time.
   */
  revision: number,
  /**
   * Seconds since 1970 (UTC). `null` if someone created one from before this was kept with the same
   * content, because then nothing is saved.
   */
  changed_at: number | null,
};

/**
 * The record of a product.
 */
export type SavedProduct = {
  product: Product,
  /**
   * To send when saving it, as in a customer.
   */
  revision: number,
  /**
   * The code and the description never change again (Despacho n.º 8632/2014, 3.3.5).
   */
  has_documents: boolean,
  usual: UsualTerms,
  /**
   * As in `ListedProduct`, after saving.
   */
  price: CurrentPrice | null,
  vat: CurrentVat | null,
  /**
   * The usual price that went away because it was for another unit. `null` once there is another. The screen says
   * it right after saving.
   */
  dropped_price: Decimal | null,
};

/**
 * What goes in the address to look for something.
 */
export type Search = {
  /**
   * Each word is part of the name, the code or the NIF, with or without accents. If nothing has them, the answer
   * has the names that look like it.
   */
  q: string | null,
  /**
   * The `next` of the page before.
   */
  after: string | null,
  /**
   * From 1 to 200. Without it, 50.
   */
  limit: number | null,
};

/**
 * A password or a code that is used once, in what someone sends. It never shows in a log, and no answer can
 * have one: the only thing that an answer gives like this is a [`NewSecret`].
 */
export type Secret = string;

export type SendByEmail = {
  /**
   * The screen chooses it when the person asks to send, and keeps it until it knows what happened. Asking again with the
   * same one never sends another: it only says what happened to that one, whatever changed since then. To try again
   * after `refused` or `unknown`, it chooses another.
   */
  id: string,
  /**
   * `DocumentEmails::fingerprint`, of what the person saw.
   */
  fingerprint: string,
  /**
   * The person said that the address is right. Only needed with `is_new_address`.
   */
  address_confirmed: boolean,
};

/**
 * Something that someone sent, or tried to. The PDF and the text aren't kept.
 */
export type SentEmail = {
  /**
   * The one that the screen chose.
   */
  id: string,
  /**
   * `null` if it was `erased`.
   */
  to: string | null,
  /**
   * Of the email of the customer that counted then, with what they had answered.
   */
  revision: number,
  user_code: string,
  /**
   * Seconds since 1970 (UTC).
   */
  at: number,
  is_original: boolean,
  outcome: EmailOutcome,
  /**
   * Only with `refused`.
   */
  refused: EmailRefusal | null,
  /**
   * Someone said that it went to the wrong person.
   */
  mistake: EmailMistake | null,
  /**
   * From this day on, nothing asks for the address any longer, and an administrator can erase it: ten whole years after the
   * one of the document, or three years after someone said that it was a mistake (docs/base-de-dados.md).
   */
  erase_from: Day,
  erased: ErasedAddress | null,
};

export type Series = {
  id: string,
  kind: SeriesKind,
  code: string,
  cash_vat: boolean,
  training: boolean,
};

export type SeriesCode = {
  kind: SeriesKind,
  code: string,
};

/**
 * What a series has: the kinds of `DocumentKind`, and receipts.
 */
export type SeriesKind = "FT"
  | "FS"
  | "FR"
  | "ND"
  | "NC"
  | "RG";

/**
 * Only the ones that are open.
 */
export type SeriesList = {
  items: Array<Series>,
  /**
   * What the screen needs to create another one. `null` for whoever can't, which is everyone but an administrator.
   */
  to_create: SeriesToCreate | null,
};

export type SeriesToCreate = {
  /**
   * When the screen has to ask if the code was ever used. It sends the answer in `confirms_never_used`, and without it
   * `createSeries` is refused with `may_have_been_used`.
   */
  asks_if_used: AsksIfUsed,
  /**
   * A code for each kind that the program can create, to have already written. The person can change it.
   */
  codes: Array<SeriesCode>,
};

/**
 * Who is signed in to a company. The session itself only goes in the cookie, and never here. Each company has its
 * own (docs/duvidas-at.md, 4.4).
 */
export type Session = {
  /**
   * Which session this is. The screen says it in every request that needs one, and the server refuses it if
   * it isn't the one of the cookie (docs/contrato.md). It isn't a secret: nobody can sign in with it.
   */
  entry: string,
  /**
   * The one in the address of the other requests.
   */
  company_id: string,
  /**
   * Always there, or someone could change a password without knowing of which company it is.
   */
  company_name: string,
  /**
   * Two companies can have the same name.
   */
  company_nif: string,
  login: string,
  /**
   * Someone asked for another password. Until it changes, `membership` is `null` and every other request to
   * this company answers `must_change_password`.
   */
  must_change_password: boolean,
  membership: Membership | null,
};

/**
 * The companies where this browser has a session that still works.
 */
export type Sessions = {
  /**
   * By the name of the company. The ones that wait for another password come last.
   */
  items: Array<Session>,
  /**
   * The companies that didn't answer in time. Nobody knows if there is still a session.
   */
  unanswered: Array<string>,
};

/**
 * How many cents a credit note has more than its lines, or less if it's below zero. If all are zero, the cents
 * only go from one VAT rate to another.
 */
export type Settled = {
  /**
   * Without VAT.
   */
  net: Decimal,
  vat: Decimal,
  /**
   * It can move without the others, because only the total is rounded.
   */
  gross: Decimal,
};

export type SignIn = {
  login: string,
  password: Secret,
};

/**
 * For someone who doesn't have the address of the company. The answer says which one it is, and only if all of
 * this is right.
 */
export type SignInByNif = {
  nif: string,
  login: string,
  password: Secret,
};

/**
 * What is left after leaving every company.
 */
export type SignedOutOfAll = {
  /**
   * The companies that didn't answer in time. Those sessions didn't end, and the browser still has them.
   */
  unanswered: Array<string>,
};

/**
 * What is charged in one region at one VAT rate.
 */
export type Tax = {
  tax_region: string,
  vat_category: VatCategory,
  vat_percent: Decimal,
  base: Decimal,
  vat: Decimal,
};

export type Totals = {
  taxes: Array<Tax>,
  /**
   * Without VAT. Like the VAT and the amounts of each rate, it can have up to ten decimal places, and shows with two
   * (docs/contrato.md).
   */
  net: Decimal,
  vat: Decimal,
  /**
   * The only one that is rounded.
   */
  gross: Decimal,
  /**
   * `false` if the amounts of the lines, as they show, don't give the total to the cent. Nothing is wrong: they
   * are rounded one by one, and the totals only after adding up the lines of each rate. The screen says so
   * (docs/contrato.md). What `settled` explains by itself doesn't count.
   */
  lines_add_up: boolean,
  /**
   * `false` if the rates, the base and the VAT, as they show, don't give the total to the cent. Nothing is wrong
   * here either, and the screen says so. What `settled` explains by itself doesn't count.
   */
  totals_add_up: boolean,
  /**
   * Only in a credit note that takes the cents that the ones before it rounded away. The screen says it in the
   * words of the PDF (docs/contrato.md).
   */
  settled: Settled | null,
};

/**
 * As it is in the database.
 */
export type UnknownActivity = {
  name: string,
  of: string | null,
};

/**
 * What a line with a product usually has. It only fills in what someone is about to write, so it can always
 * change, even after the first document.
 */
export type UsualTerms = {
  /**
   * Without VAT. `null` if nobody said it, as in the other two.
   */
  unit_price: Decimal | null,
  /**
   * Without the percentage, which depends on the day and on the region.
   */
  vat_category: VatCategory | null,
  /**
   * Needed without VAT, and only then.
   */
  exemption_code: string | null,
};

/**
 * `TaxCode` in SAF-T, and `NS` for what is outside the scope of VAT.
 */
export type VatCategory = "ISE"
  | "RED"
  | "INT"
  | "NOR"
  | "NS";

/**
 * What a line that corrects only the VAT changes. The line itself has the rate it should have had.
 */
export type VatCorrection = {
  /**
   * The rate that was charged.
   */
  charged_vat_category: VatCategory,
  charged_vat_percent: Decimal,
  /**
   * What was left of the line, without VAT. It doesn't count for the total of the note.
   */
  vat_base: Decimal,
  charged_vat: Decimal,
  due_vat: Decimal,
};

export type VatSource = "record"
  | "last_sale"
  | "buyer"
  | "abroad";

/**
 * Someone has to confirm it. The codes are the same as in `FieldCode`.
 */
export type Warning = "future_date"
  | "clock_behind"
  | "unusual_vat_rate"
  | "from_a_copy"
  | "paid_earlier"
  | "may_pay_invoice"
  | "repeated_payment"
  | "large_sale_in_cash"
  | "repeated_receipt"
  | "sale_stands"
  | "cents_differ"
  | "less_than_invoice"
  | "units_not_returned"
  | "vat_corrected_since";

/**
 * Tax that the customer kept, to hand it over to the state. One document can have several, such as when it has two
 * kinds of income.
 */
export type Withholding = {
  /**
   * One of the lines of the receipt.
   */
  document_id: string,
  kind: WithholdingKind,
  /**
   * The law it's based on. In stamp duty, only the code of the item in its table, such as `22.2`. Up to 60
   * characters (Portaria n.º 302/2016, annex I, 4.4.4.16.2). It can't be empty, which is our choice. The screen
   * suggests the ones of [`WITHHOLDING_LAWS`].
   */
  description: string,
  amount: Decimal,
};

/**
 * `WithholdingTaxType` in SAF-T (Portaria n.º 302/2016, annex I, 4.4.4.16.1): income tax of a person
 * (`IRS`) or of a company (`IRC`), and stamp duty (`IS`).
 */
export type WithholdingKind = "IRS"
  | "IRC"
  | "IS";
