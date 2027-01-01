//! The hosted servers' gate against the tool lists the servers publish
//! themselves (as read on 2026-12-25), and against every call the reviews of
//! NI-W6's follow-up found an approval accepted for that it did not say.

use serde_json::json;

use super::bind::{decimal, ONE};
use super::*;

/// Every tool of Ramp's spec not marked read-only.
const RAMP_WRITES: &str = "
accept_booking_price_update activate_card add_user_to_shared_fund apply_blank_canvas_workflow_edits approve_or_reject_bill
approve_or_reject_reimbursement approve_or_reject_request approve_or_reject_transaction archive_spend_allocation attach_receipt_to_reimbursement
attach_receipt_to_transaction award_sourcing_event cancel_reimbursement_payment change_vendor_ownership change_vendor_status close_sourcing_event
complete_transaction_revision create_accounts_receivable_customer create_accounts_receivable_customer_contact create_accounts_receivable_draft_invoice
create_accounts_receivable_product create_and_submit_intake_request_with_fields create_blanket_purchase_order_release
create_client_financing_application create_department create_draft_bill create_draft_spend_request_from_sourcing_event create_financial_plan
create_mileage_reimbursement create_payee create_ramp_only_accounting_field create_reimbursement_from_receipt create_rfx create_tracking_category
create_tracking_category_options create_trip create_vendor_agreement_from_document create_vendor_contact deactivate_tracking_category
deactivate_tracking_category_options delete_comment delete_financial_plan delete_procurement_draft delete_reimbursement delete_spend_program
delete_trip duplicate_reimbursement edit_comment edit_financial_plan edit_financial_plan_dimensions edit_financial_plan_spend edit_reimbursement
edit_tracking_category_applicability edit_tracking_category_settings edit_transaction edit_user_role_on_shared_fund enable_shared_fund_access
escalate_hotel_payment_issue export_vendors fund_x402_wallet generate_contract_renewal_brief get_agent_card_creds get_purchase_order_download_link
invite_client_to_review_financing_application invite_team_members invite_vendors_to_rfx issue_from_spend_program issue_one_off_funds
issue_purchase_order issue_purchase_order_copy issue_purchase_order_for_bill limit_increase lock_or_unlock_card lock_or_unlock_router_api_key
lock_or_unlock_spend_allocation lock_or_unlock_spend_allocation_member manage_rfx_collaborators mark_rfx_graded mark_transaction_missing_receipt
pay_with_x402 post_comment procurement_draft procurement_submit procurement_upload_file_content provide_no_receipt_reason provision_x402_wallet
publish_rfx ramp_bulk_close_purchase_orders ramp_bulk_reopen_purchase_orders redeem_statement_credit remind_bill_approvers remove_router_api_key_limit
remove_traveler_loyalty_program remove_user_from_shared_fund rename_department rename_tracking_category_options reporting_create_report
request_bill_invoice_upload_link request_contract_document_upload_link request_issue_purchase_order_document_upload_link
request_plugin_marketplace_sandbox request_procurement_file_upload_link request_receipt_upload_link request_transaction_repayment resend_invite
resubmit_reimbursement return_rfx_to_draft revoke_procurement_request_access revoke_rfx_vendor_invitation save_plugin_marketplace_draft
send_booking_confirmation_email send_rfx_response_reminder set_contract_owners set_contract_renewal_status set_decline_buffer set_rfx_cover_sheet
set_rfx_pricing_sheet set_rfx_vendor_invitation_contact set_router_api_key_limit set_traveler_loyalty_program share_procurement_request
submit_car_cancellation submit_car_rental_booking submit_draft_bill submit_feedback submit_flight_booking submit_flight_cancellation
submit_flight_modification submit_fund_request submit_hotel_booking submit_hotel_cancellation submit_plugin_to_marketplace submit_reimbursement
terminate_router_api_key toggle_contract_renewal_reminders transfer_spend_allocation_ownership travel_request_action travel_support_handoff
unarchive_spend_allocation unlock_fraud_locked_card update_category_restrictions update_client_financing_application update_contract_details
update_draft_bill update_financial_plan_settings update_fund_entity update_fund_start_date update_merchant_restrictions
update_procurement_request_form_answers update_purchase_order_owner update_rfx update_router_model_policy update_router_spend_limit
update_router_workload update_spend_allocation_interval update_submitted_procurement_request update_transaction_amount_limit update_travel_preferences
update_traveler_profile update_trip update_vendor_accounting_defaults update_vendor_details upload_receipt_file withdraw_x402_wallet
";

/// Brex's tools marked Write, but the draft and the paperwork.
const BREX_HELD: &str = "
add_comment approve_card_expense approve_reimbursement assign_limit_for_card_expenses cancel_reimbursement reject_card_expense reject_reimbursement
remove_receipts_from_expense replace_attendees_for_card_expense resolve_comment_request set_card_expense_attendees submit_reimbursement
update_reimbursement assign_limit_to_card cancel_card create_employee_card create_purchasing_card create_spend_limit create_spend_limit_card lock_card
modify_spend_limit_membership reopen_spend_limit replace_card ship_physical_card transfer_card unlock_card update_employee_card update_purchasing_card
update_spend_limit update_spend_limit_card create_accounting_field_values create_accounting_fields delete_accounting_field_values
delete_accounting_fields update_accounting_field_values update_accounting_fields update_accounting_records submit_feedback
";

/// PandaDoc's writes, but a draft's own.
const PANDADOC_HELD: &str = "
documents_archive documents_auto_reminders_update documents_link documents_reminder_send documents_send documents_status_change content_edit
recipients_add_cc recipients_delete recipients_edit recipients_reassign templates_approval_workflow_update templates_create templates_delete
templates_duplicate templates_update templates_create_from_html_design contacts_create catalog_category_create catalog_category_delete
catalog_category_update catalog_item_create catalog_item_delete catalog_item_update quotes_update feedback_submit
";

/// PayPal's writes, but an invoice's and a series' drafts.
const PAYPAL_HELD: &str = "
activate_recurring_series cancel_recurring_series delete_recurring_series send_invoice send_invoice_reminder cancel_sent_invoice delete_invoice
setup_invoice_auto_reminders update_invoice_auto_reminder update_invoicing cancel_invoice_auto_reminder record_payment_for_invoice
record_refund_for_invoice create_conditional_rules_for_invoice create_product update_product create_subscription_plan create_subscription
cancel_subscription update_subscription create_shipment_tracking update_shipment_tracking create_order pay_order accept_dispute_claim update_plan
create_refund
";

/// Mercury's writes, but the draft and the paperwork.
const MERCURY_HELD: &str = "
requestSendMoney requestTransferMoney createRecipient cancelApprovalRequest createCategory editCategory updateTransaction updateBudget archiveBudget
assignTransactionToBudget detachTransactionReceipt createReimbursement updateReimbursement cancelReimbursement approveReimbursement denyReimbursement
markReimbursementPaid createSpendRequest updateSpendRequest cancelSpendRequest denySpendRequest setSpendRequestsEnabled categorizeBooksTransactions
createBooksCategorizationRule deleteBooksCategorizationRule bulkCreateBooksJournalEntries bulkUpdateBooksJournalEntries bulkDeleteBooksJournalEntries
createBooksLedgers setBooksLedgerOpeningBalances createBooksBill createBooksInvoice createBooksPaymentApplications matchBooksPayrollPayment
createBooksClose undoBooksClose
";

fn need(integration: &str, tool: &str, args: &Value) -> Need {
    match classify_remote(integration, tool, args) {
        Gate::Held(need) => need,
        Gate::Pass => panic!("{integration} {tool} passed: {args}"),
    }
}

fn passes(integration: &str, tool: &str, args: &Value) -> bool {
    classify_remote(integration, tool, args) == Gate::Pass
}

/// A finance approval: its action, its total in minor units, its facts.
fn yes(integration: &str, action: &str, currency: &str, total: Option<i64>, facts: &[(&str, &str)]) -> PartSpec {
    serde_json::from_value(json!({
        "kind": "preflight_approval", "action": action, "target": "Acme", "undo": "Undo it", "category": "finance", "integration_id": integration,
        "facts": facts.iter().map(|(label, value)| json!({ "label": label, "value": value })).collect::<Vec<_>>(),
        "totals": { "currency": currency, "total": total },
    }))
    .unwrap()
}

const NDA: &str = "del_01JD0000000000000000000001";
const NDA_REVISION: &str = "rev_01JD0000000000000000000001";
/// What the NDA says, in PandaDoc and in the Deliverable pinned for it.
const NDA_TEXT: &str = "# NDA\n\nBetween **Acme** and **Dana**.";

/// PandaDoc's answer to a read of a document's text.
fn says(text: &str) -> Value {
    json!({ "format": "markdown", "content": text })
}

/// The Deliverable [`signed`] pins, as the hub read it.
fn pinned(text: &str) -> PinnedDeliverable {
    PinnedDeliverable { norm_sha256: pill_proto::sha256_hex(provider::normalize_doc_text(text).as_bytes()), changed: pill_proto::Revision::ZERO, provider: None, external_id: None, external_version: None }
}

/// A signature approval: its signers as (email, role, order), its facts; a
/// Deliverable pinned at its revision.
fn signed(action: &str, signers: &[(&str, &str, Option<u16>)], facts: &[(&str, &str)]) -> PartSpec {
    serde_json::from_value(json!({
        "kind": "preflight_approval", "action": action, "target": "Acme", "undo": "Void it", "category": "signature", "integration_id": "pandadoc",
        "facts": facts.iter().map(|(label, value)| json!({ "label": label, "value": value })).collect::<Vec<_>>(),
        "deliverables": [{ "deliverable": NDA, "revision": NDA_REVISION, "title": "NDA" }],
        "signers": signers.iter().map(|(email, role, order)| json!({ "name": email, "email": email, "role": role, "order": order })).collect::<Vec<_>>(),
    }))
    .unwrap()
}

/// Whether a yes fits a call, each of the reads the hub makes first answered
/// in turn. A document sent says what its pinned Deliverable does, where its
/// text is no part of `answers`.
fn fits_read(spec: &PartSpec, integration: &str, tool: &str, args: &Value, answers: &[Value]) -> Result<(), String> {
    let mut need = need(integration, tool, args);
    let PartSpec::PreflightApproval { signers, .. } = spec else { panic!() };
    let emails: Vec<String> = signers.iter().filter_map(|s| s.email.clone()).collect();
    let reads = first_reads(&need, args, &emails)?;
    let mut answers = answers.to_vec();
    if need.dispatch {
        need.hosted.as_mut().unwrap().pinned_deliverables.insert((NDA.parse().unwrap(), NDA_REVISION.parse().unwrap()), Ok(pinned(NDA_TEXT)));
        if answers.len() == 1 {
            answers.push(says(NDA_TEXT));
        }
    }
    assert_eq!(reads.len(), answers.len(), "{tool}: {reads:?}");
    for (read, answer) in reads.iter().zip(&answers) {
        // What the hub reads is itself unheld.
        assert!(passes(integration, read.tool, &read.args), "{read:?}");
        // And said to be, so no `runtime.tier_tools` leaves it out.
        assert!(crate::mcp_proxy::HUB_CALLED_TOOLS.iter().any(|(id, tools)| *id == integration && tools.contains(&read.tool)), "{integration}: HUB_CALLED_TOOLS leaves out {}", read.tool);
        learn(&mut need, read, answer)?;
    }
    approval_fits(spec, &need, None, &Call::Remote(args))
}

fn fits(spec: &PartSpec, integration: &str, tool: &str, args: &Value) -> Result<(), String> {
    fits_read(spec, integration, tool, args, &[])
}

fn no(result: Result<(), String>, why: &str) {
    let said = result.expect_err(why);
    assert!(said.contains(why), "wanted `{why}`: {said}");
}

const CHARGE: &str = "ch_3PabcdEFGH12345678";

/// Stripe's write tool, in a live account.
fn write(operation: &str, parameters: Value) -> Value {
    json!({ "stripe_api_operation_id": operation, "parameters": parameters, "livemode": true, "stripe_context": "acct_1Acme" })
}

/// A Stripe approval: the account and mode are on every card.
fn stripe_yes(action: &str, currency: &str, total: Option<i64>, facts: &[(&str, &str)]) -> PartSpec {
    let mut all = vec![("Livemode", "true"), ("Stripe context", "acct_1Acme")];
    all.extend(facts);
    yes(STRIPE, action, currency, total, &all)
}

#[test]
fn every_published_read_passes_and_every_published_write_is_held() {
    let none = json!({});
    for (integration, reads, held) in [
        (RAMP, &reads::RAMP[..], ""),
        (BREX, &reads::BREX[..], BREX_HELD),
        (PANDADOC, &reads::PANDADOC[..], PANDADOC_HELD),
        (PAYPAL, &reads::PAYPAL[..], PAYPAL_HELD),
        (MERCURY, &reads::MERCURY[..], MERCURY_HELD),
        (STRIPE, &reads::STRIPE[..], "stripe_api_write atlas_company_formation convert_currency send_money setup_recipient transfer_money send_stripe_feedback create_refund"),
    ] {
        for tool in reads {
            assert!(passes(integration, tool, &none), "{integration} {tool} reads");
        }
        for tool in held.split_whitespace() {
            let need = need(integration, tool, &none);
            assert_eq!(need.category, if integration == PANDADOC { PreflightKind::Signature } else { PreflightKind::Finance }, "{integration} {tool}");
            assert!(!reads.contains(&matched(integration, tool).as_str()), "{tool}");
        }
    }
    for (integration, tool) in [(MERCURY, "retrieveBooksJournalEntry"), (MERCURY, "listTransactions"), (BREX, "brex-analytics"), (RAMP, "ramp_get_1099_filing_quote"), (RAMP, "ramp_get_bill_details"), (PANDADOC, "templates_list_v2")] {
        assert!(passes(integration, tool, &none), "{integration} {tool}");
    }
    // Ramp's drafts, paperwork and the one link its spec does not mark a read.
    const UNHELD: &str = "create_draft_bill update_draft_bill create_accounts_receivable_draft_invoice procurement_draft create_reimbursement_from_receipt create_mileage_reimbursement
        attach_receipt_to_reimbursement upload_receipt_file request_receipt_upload_link request_bill_invoice_upload_link request_procurement_file_upload_link
        request_issue_purchase_order_document_upload_link provide_no_receipt_reason edit_transaction get_purchase_order_download_link";
    let unheld: Vec<&str> = UNHELD.split_whitespace().collect();
    for tool in RAMP_WRITES.split_whitespace() {
        assert_eq!(passes(RAMP, &format!("ramp_{tool}"), &none), unheld.contains(&tool), "{tool}");
    }
    for (integration, tools) in [
        (BREX, "attach_receipt_to_card_expense create_receipt create_reimbursement_draft open_file_upload_panel update_expense_memo upload_receipt_file create_file_upload"),
        (PANDADOC, "documents_create documents_create_from_html_design documents_duplicate documents_fields_assign files_request_upload_url"),
        (MERCURY, "createBudget createReceiptUploadUrl matchReceipt createAttachmentUploadUrl attachUploadToTransaction"),
        (PAYPAL, "create_invoice create_recurring_series"),
    ] {
        for tool in tools.split_whitespace() {
            assert!(passes(integration, tool, &none), "{integration} {tool}");
        }
    }
}

#[test]
fn a_tool_pill_has_never_seen_is_held_however_it_is_called() {
    // Names shaped like reads are no reads (F7).
    for integration in [STRIPE, PANDADOC, PAYPAL, MERCURY, RAMP, BREX] {
        for tool in ["get_card_pan", "getCardNumber", "get_card_pin", "get_api_key", "list_secrets", "search_and_pay", "resolve_dispute", "cards_get", "wire_everything", "", "do"] {
            assert!(!passes(integration, tool, &json!({ "readOnly": true })), "{integration} {tool}");
        }
    }
    assert!(!passes(RAMP, "ramp_resolve_dispute", &json!({})));
    for integration in [STRIPE, PAYPAL, MERCURY, RAMP, BREX] {
        let args = json!({ "target_id": "t-1" });
        no(fits(&yes(integration, "Approve the wire", "USD", None, &[("Target ID", "t-1")]), integration, "wire_everything", &args), "wire_everything");
        no(fits(&yes(integration, "Run wire_everything_twice", "USD", None, &[("Target ID", "t-1")]), integration, "wire_everything", &args), "does not name");
        no(fits(&yes(integration, "Run wire_everything", "USD", None, &[]), integration, "wire_everything", &args), "`Target ID`: `t-1`");
        assert_eq!(fits(&yes(integration, "Run wire_everything", "USD", None, &[("Target ID", "t-1")]), integration, "wire_everything", &args), Ok(()));
    }
    assert!(passes("better-stack", "send_money", &json!({})), "another integration's tools are not held here");
}

// ----------------------------------------------------- F1: every value is said

#[test]
fn f1_every_argument_is_bound_or_named() {
    // Ramp's x402 payment: its units and payee cannot be said on a card.
    let x402 = json!({ "accepted": { "scheme": "exact", "maxAmountRequired": "500000000", "payTo": "0xabc", "asset": "0xusdc" }, "resource": "https://api.example.com" });
    no(fits(&yes(RAMP, "Pay with ramp_pay_with_x402", "USD", Some(100), &[]), RAMP, "ramp_pay_with_x402", &x402), "smallest units");
    // Elsewhere the same key is an amount.
    no(fits(&yes(RAMP, "Run some_payment", "USD", Some(100), &[]), RAMP, "some_payment", &json!({ "maxAmountRequired": "5000", "currency": "USD" })), "not the approved");

    let price = |value: &str| json!({ "subscription_id": "I-1", "currency_code": "USD", "fixed_price": { "value": value, "sequence": 1 } });
    let ten = yes(PAYPAL, "Update Acme's subscription", "USD", Some(1_000), &[("Subscription ID", "I-1"), ("Sequence", "1")]);
    assert_eq!(fits(&ten, PAYPAL, "update_subscription", &price("10.00")), Ok(()));
    no(fits(&ten, PAYPAL, "update_subscription", &price("9999.00")), "USD 9999.00 is not the approved USD 10.00");
    // A plan's changes are a text: said whole or refused.
    let plan = json!({ "plan_id": "P-1", "operations": "[{\"op\":\"replace\",\"path\":\"/price\",\"value\":\"9999\"}]" });
    no(fits(&yes(PAYPAL, "Run update_plan", "USD", None, &[("Plan ID", "P-1")]), PAYPAL, "update_plan", &plan), "9999");

    let issue = |more: Value| {
        let mut args = json!({ "spend_intent_uuid": "si-1", "spend_amount": "100.00", "spend_currency": "USD", "user_ids": ["u-1"] });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let one = yes(RAMP, "Issue Dana's travel fund", "USD", Some(10_000), &[("Spend intent UUID", "si-1"), ("User IDs", "u-1")]);
    assert_eq!(fits(&one, RAMP, "ramp_issue_from_spend_program", &issue(json!({}))), Ok(()));
    no(fits(&one, RAMP, "ramp_issue_from_spend_program", &issue(json!({ "issue_to_all_users": true }))), "`Issue to all users`: `true`");
    let all = yes(RAMP, "Issue the travel fund", "USD", Some(10_000), &[("Spend intent UUID", "si-1"), ("User IDs", "u-1"), ("Issue to all users", "true")]);
    no(fits(&all, RAMP, "ramp_issue_from_spend_program", &issue(json!({ "issue_to_all_users": true }))), "cannot count");
    no(fits(&one, RAMP, "ramp_issue_from_spend_program", &issue(json!({ "spend_amount": null }))), "names no amount");

    // A fund each, every day.
    let funds = |users: Value| issue(json!({ "spend_amount": "5000.00", "spend_interval": "DAILY", "user_ids": users }));
    let facts = [("Spend intent UUID", "si-1"), ("User IDs", "u-1, u-2, u-3"), ("Spend interval", "DAILY")];
    let three = funds(json!(["u-1", "u-2", "u-3"]));
    no(fits(&yes(RAMP, "Issue funds", "USD", Some(500_000), &facts), RAMP, "ramp_issue_from_spend_program", &three), "USD 15000.00 is not the approved USD 5000.00");
    no(fits(&yes(RAMP, "Issue funds", "USD", Some(1_500_000), &facts[..2]), RAMP, "ramp_issue_from_spend_program", &three), "`Spend interval`: `DAILY`");
    assert_eq!(fits(&yes(RAMP, "Issue funds", "USD", Some(1_500_000), &facts), RAMP, "ramp_issue_from_spend_program", &three), Ok(()));

    let buffer = json!({ "allowed_overage_percent": 100, "target_type": "business" });
    no(fits(&yes(RAMP, "Run ramp_set_decline_buffer at 5%", "USD", None, &[("Allowed overage percent", "5"), ("Target type", "business")]), RAMP, "ramp_set_decline_buffer", &buffer), "`Allowed overage percent`: `100`");
    assert_eq!(fits(&yes(RAMP, "Run ramp_set_decline_buffer", "USD", None, &[("Allowed overage percent", "100"), ("Target type", "business")]), RAMP, "ramp_set_decline_buffer", &buffer), Ok(()));

    // Live or sandbox, and whose account.
    let payout = write("PostPayouts", json!({ "amount": 4900, "currency": "usd" }));
    no(fits(&yes(STRIPE, "Pay out in the sandbox", "USD", Some(4_900), &[("Livemode", "false"), ("Stripe context", "acct_1Acme")]), STRIPE, "stripe_api_write", &payout), "`Livemode`: `true`");
    no(fits(&yes(STRIPE, "Pay out December", "USD", Some(4_900), &[("Livemode", "true"), ("Stripe context", "acct_1Eve")]), STRIPE, "stripe_api_write", &payout), "acct_1Acme");
    assert_eq!(fits(&stripe_yes("Pay out December", "USD", Some(4_900), &[]), STRIPE, "stripe_api_write", &payout), Ok(()));
}

#[test]
fn f1_no_amount_key_is_dropped() {
    for key in ["maxAmountRequired", "partial_amount", "partial_refund_amount", "required_amount", "confirmed_amount", "current_amount", "one_off_amount", "pay_off_amount", "write_off_amount", "fixed_price", "spending_limit", "total_cost"] {
        no(fits(&yes(BREX, "Run some_tool", "USD", Some(100), &[]), BREX, "some_tool", &json!({ key: 500, "currency": "USD" })), "USD 500.00 is not the approved USD 1.00");
    }
    // What is no amount is named, never ignored: percentages, thresholds,
    // flags either way, words where a figure was looked for, what is cleared.
    for (key, value, label, said) in [("tax_percent", json!(20), "Tax percent", "20"), ("amount_threshold", json!(500), "Amount threshold", "500"), ("enabled", json!(false), "Enabled", "false"), ("cost_center", json!("Ops"), "Cost center", "Ops"), ("limit_id", json!(""), "Limit ID", "none"), ("amount", Value::Null, "Amount", "none")] {
        let args = json!({ key: value });
        no(fits(&yes(BREX, "Run some_tool", "USD", None, &[]), BREX, "some_tool", &args), &format!("`{label}`: `{said}`"));
        assert_eq!(fits(&yes(BREX, "Run some_tool", "USD", None, &[(label, said)]), BREX, "some_tool", &args), Ok(()), "{key}");
    }
    // The same words mean more inside Stripe's own parameters: charge it now,
    // block its card. Its form fields are read by nothing here.
    let intent = write("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd", "confirm": true }));
    no(fits(&stripe_yes("Charge Acme's payment", "USD", Some(4_900), &[]), STRIPE, "stripe_api_write", &intent), "`Confirm`: `true`");
    let form = write("PostSubscriptions", json!({ "customer": "cus_Acme", "items[0][price_data][unit_amount]": 4900, "items[0][quantity]": 100 }));
    no(fits(&stripe_yes("Create Acme's subscription", "USD", Some(4_900), &[("Customer", "cus_Acme")]), STRIPE, "stripe_api_write", &form), "form fields");
    // A document's approval has no total: its amounts are named.
    let prices = json!({ "document_id": "doc-1", "currency": "USD", "price": 900 });
    no(fits(&signed("Run some_tool", &[], &[("Document ID", "doc-1")]), PANDADOC, "some_tool", &prices), "`Price`: `900`");
    // A figure is said plainly, never in brackets after another.
    no(fits(&yes(BREX, "Run some_tool", "USD", None, &[("Seats", "1 (100)")]), BREX, "some_tool", &json!({ "seats": 100 })), "`Seats`: `100`");
    // Why the agent calls is nobody's to approve.
    assert_eq!(fits(&yes(BREX, "Run some_tool", "USD", None, &[]), BREX, "some_tool", &json!({ "rationale": "asked", "memo": "Client lunch", "idempotency_key": "k" })), Ok(()));
    // Ramp's list of what the person typed is so on its memo edit alone (E8).
    no(fits(&yes(BREX, "Run some_tool", "USD", None, &[]), BREX, "some_tool", &json!({ "user_submitted_fields": ["amount"] })), "`User submitted fields`: `amount`");
}

#[test]
fn f1_a_fact_is_said_word_for_word_where_the_member_saw_it() {
    let args = json!({ "sourceAccountId": "acc-1", "note": "x" });
    let one = |facts: &[(&str, &str)]| fits(&yes(MERCURY, "Run some_tool", "USD", None, facts), MERCURY, "some_tool", &args);
    for fact in [("Source account ID", "acc-1"), ("source_account_id", " acc-1 "), ("Source Account Id", "Acme checking (acc-1)")] {
        assert_eq!(one(&[fact]), Ok(()), "{fact:?}");
    }
    for facts in [&[("Source account ID", "acc-12")][..], &[("Source account ID", "ACC-1")], &[("Source account ID", "acc-1, acc-2")], &[("Source account ID", "acc-1"), ("Source account ID", "acc-9")], &[("Account", "acc-1")], &[("Source account ID", "not acc-1")]] {
        assert!(one(facts).is_err(), "{facts:?}");
    }
    // Past what the card draws (240 characters), it was never seen; a long
    // text goes on over several facts.
    let long = ["word"; 80].join(" ");
    let args = json!({ "message": long });
    let ask = |facts: &[(&str, &str)]| fits(&yes(MERCURY, "Run some_tool", "USD", None, facts), MERCURY, "some_tool", &args);
    assert!(ask(&[("Message", &long)]).is_err());
    assert_eq!(ask(&[("Message", &long[..199]), ("Message", &long[200..])]), Ok(()));
    // Records that differ in two ways are told apart; two amounts cannot be.
    let members = json!({ "members": [{ "user_id": "u-1", "role": "owner" }, { "user_id": "u-2", "role": "viewer" }] });
    no(fits(&yes(BREX, "Run some_tool", "USD", None, &[("User ID", "u-1, u-2"), ("Role", "owner, viewer")]), BREX, "some_tool", &members), "`Members 1 user ID`: `u-1`");
    let limits = json!({ "currency": "USD", "cards": [{ "user_id": "u-1", "limit": 500 }, { "user_id": "u-2", "limit": 1 }] });
    no(fits(&yes(BREX, "Issue cards", "USD", Some(50_100), &[("User ID", "u-1, u-2")]), BREX, "create_employee_card", &limits), "one call for each");
}

// ---------------------------------------------------------- F2: one operation

#[test]
fn f2_a_yes_for_one_operation_never_covers_another() {
    let card = json!({ "card_id": "card-1" });
    let ask = |action: &str, tool: &str| fits(&yes(BREX, action, "USD", None, &[("Card ID", "card-1")]), BREX, tool, &card);
    let ways = [("Lock Dana's card", "lock_card"), ("Unlock Dana's card", "unlock_card"), ("Replace Dana's card", "replace_card"), ("Ship Dana's card", "ship_physical_card"), ("Transfer Dana's card", "transfer_card"), ("Update Dana's card", "update_purchasing_card"), ("Cancel Dana's card", "cancel_card")];
    for (action, own) in ways {
        for (_, tool) in ways {
            assert_eq!(ask(action, tool).is_ok(), own == tool, "{action} / {tool}: {:?}", ask(action, tool));
        }
    }
    for (action, tool, id) in [("Reject Dana's reimbursement", "markReimbursementPaid", "reimbursementId"), ("Deny Dana's reimbursement", "approveReimbursement", "reimbursementId"), ("Approve Dana's reimbursement", "denyReimbursement", "reimbursementId")] {
        // One that is approved is read first.
        let read = [json!({ "id": "r-1", "amount": 84.25, "currency": "USD", "submitterUserId": "u-1" })];
        let answers = if tool == "approveReimbursement" { &read[..] } else { &[] };
        no(fits_read(&yes(MERCURY, action, "USD", None, &[("Reimbursement ID", "r-1")]), MERCURY, tool, &json!({ id: "r-1" }), answers), "names another operation");
    }
    assert_eq!(fits(&yes(MERCURY, "Mark Dana's reimbursement as paid", "USD", None, &[("Reimbursement ID", "r-1")]), MERCURY, "markReimbursementPaid", &json!({ "reimbursementId": "r-1" })), Ok(()));
    // Stripe's steps of one invoice are four operations.
    let invoice = json!({ "id": "in_1", "object": "invoice", "customer_name": "Acme", "currency": "usd", "total": 4900, "amount_remaining": 4900 });
    let steps = [("Send invoice 12", "PostInvoicesInvoiceSend"), ("Finalize invoice 12", "PostInvoicesInvoiceFinalize"), ("Pay invoice 12", "PostInvoicesInvoicePay")];
    for (action, own) in steps {
        for (_, operation) in steps {
            let got = fits_read(&stripe_yes(action, "usd", Some(4_900), &[("Invoice", "in_1")]), STRIPE, "stripe_api_write", &write(operation, json!({ "invoice": "in_1" })), std::slice::from_ref(&invoice));
            assert_eq!(got.is_ok(), own == operation, "{action} / {operation}: {got:?}");
        }
        let edit = write("PostInvoicesInvoice", json!({ "invoice": "in_1" }));
        assert!(fits(&stripe_yes(action, "usd", None, &[("Invoice", "in_1")]), STRIPE, "stripe_api_write", &edit).is_err());
    }
    // The way a two-way tool is told to go.
    let travel = |way: &str| json!({ "action": way, "booking_request_id": "br-1" });
    let booking = json!({ "booking_request_id": "br-1", "total_amount": "$1,234.56 USD" });
    let trip = |action: &str, way: &str| fits_read(&yes(RAMP, action, "USD", Some(123_456), &[("Booking request ID", "br-1")]), RAMP, "ramp_travel_request_action", &travel(way), std::slice::from_ref(&booking));
    assert_eq!(trip("Approve Dana's travel request", "approve"), Ok(()));
    no(trip("Approve Dana's travel request", "reject"), "another operation");
    no(trip("Reject Dana's travel request", "approve"), "another operation");
    let member = json!({ "action": "unlock", "id": "f-1", "member_id": "m-1" });
    let facts = [("ID", "f-1"), ("Member ID", "m-1")];
    no(fits(&yes(RAMP, "Lock Dana out of the travel fund", "USD", None, &facts), RAMP, "ramp_lock_or_unlock_spend_allocation_member", &member), "another operation");
    assert_eq!(fits(&yes(RAMP, "Unlock Dana's travel fund", "USD", None, &facts), RAMP, "ramp_lock_or_unlock_spend_allocation_member", &member), Ok(()));
    // Two at once, neither, and what is not to happen.
    no(ask("Lock and cancel Dana's card", "lock_card"), "another operation");
    no(ask("Dana's card", "lock_card"), "does not begin with this operation");
    no(ask("Do not lock Dana's card", "lock_card"), "not to happen");
}

#[test]
fn f2_actions_are_read_as_a_person_writes_them() {
    for (action, acts) in [
        ("Refund the cancelled order", vec![Act::Refund]),
        ("Pay out December revenue", vec![Act::Payout]),
        ("Pay Acme for the shipping", vec![Act::Pay]),
        ("Send a reminder about the NDA", vec![Act::Remind]),
        ("Cancel the reminder", vec![Act::Cancel]),
        ("Approve the change request", vec![Act::Approve]),
        ("Set up Acme as a recipient", vec![Act::Create]),
        ("Submitting the draft bill", vec![Act::Submit]),
        ("Denied: Dana's expense", vec![Act::Reject]),
        ("Approve and pay the bill", vec![Act::Approve, Act::Pay]),
        ("The laptop", vec![]),
        ("Dispute the charge for Acme", vec![]),
        ("Block the transfer to savings", vec![]),
        ("Hold the refund for order 1042", vec![]),
        ("Block the reminder", vec![]),
        ("Remind Dana about the NDA", vec![Act::Remind]),
    ] {
        assert_eq!(acts_in(action), acts, "{action}");
    }
}

// ------------------------------------------------ F3: who signs, and in order

fn document(recipients: Value) -> Value {
    json!({ "id": "doc-1", "status": "document.draft", "content_date_modified": "2026-12-25T10:00:00Z", "recipients": recipients })
}

#[test]
fn f3_a_send_goes_to_the_cards_people_in_the_cards_order() {
    let send = json!({ "document_id": "doc-1" });
    let facts = [("Document ID", "doc-1"), ("Content date modified", "2026-12-25T10:00:00Z")];
    let ask = |signers: &[(&str, &str, Option<u16>)], recipients: Value| fits_read(&signed("Send the NDA for signature", signers, &facts), PANDADOC, "documents_send", &send, &[document(recipients)]);
    let two = json!([{ "email": "Dana@example.com", "recipient_type": "signer", "signing_order": 1 }, { "email": "sam@example.com", "recipient_type": "signer", "signing_order": 2 }]);
    assert_eq!(ask(&[("dana@example.com", "Client", Some(1)), ("sam@example.com", "Counter-signer", Some(2))], two.clone()), Ok(()));
    no(ask(&[("dana@example.com", "Client", Some(2)), ("sam@example.com", "Counter-signer", Some(1))], two.clone()), "signing order");
    no(ask(&[("dana@example.com", "", None), ("sam@example.com", "", None)], two.clone()), "signing order");
    no(ask(&[("dana@example.com", "", Some(1))], two.clone()), "sam@example.com");
    no(ask(&[("dana@example.com", "", Some(1)), ("sam@example.com", "", Some(2)), ("lee@example.com", "", Some(3))], two), "lee@example.com");
    let copied = json!([{ "email": "dana@example.com", "recipient_type": "signer", "signing_order": null }, { "email": "sam@example.com", "recipient_type": "CC" }]);
    assert_eq!(ask(&[("dana@example.com", "Client", None), ("sam@example.com", "CC", None)], copied.clone()), Ok(()));
    no(ask(&[("dana@example.com", "Client", None), ("sam@example.com", "Counter-signer", None)], copied.clone()), "only gets a copy");
    no(ask(&[("dana@example.com", "CC", None), ("sam@example.com", "CC", None)], copied), "dana@example.com signs");
    for (recipients, why) in [
        (json!([]), "lists no recipients"),
        (json!([{ "name": "Legal team", "recipient_type": "signer" }]), "no email"),
        (json!([{ "email": "dana@example.com" }]), "who signs"),
        (json!([{ "email": "dana@example.com", "recipient_type": "signer", "phone": "+15550100", "delivery_methods": { "sms": true } }]), "`Texted too`: `dana@example.com at +15550100`"),
    ] {
        no(ask(&[("dana@example.com", "", None)], recipients), why);
    }
}

#[test]
fn f3_a_recipient_change_is_checked_against_the_signer() {
    let sam = [("sam@example.com", "Counter-signer", None)];
    let ids = [("Document ID", "d-1"), ("Recipient ID", "r-1")];
    // By contact id alone: whose it is is looked up.
    let reassign = json!({ "document_id": "d-1", "recipient_id": "r-1", "new_contact_id": "c-9" });
    let ask = |signers: &[(&str, &str, Option<u16>)], args: &Value, answer: Value| fits_read(&signed("Reassign the signer to Sam", signers, &ids), PANDADOC, "recipients_reassign", args, &[answer]);
    assert_eq!(ask(&sam, &reassign, json!({ "contacts": [{ "id": "c-9", "email": "Sam@example.com" }] })), Ok(()));
    no(ask(&sam, &reassign, json!({ "contacts": [{ "id": "c-1", "email": "sam@example.com" }] })), "none of its signers is the contact");
    no(ask(&sam, &reassign, json!({ "contacts": [{ "id": "c-9", "email": "eve@evil.example" }] })), "none of its signers");
    no(ask(&sam, &reassign, json!({ "contacts": [] })), "none of its signers");
    no(ask(&[("sam@example.com", "CC", None)], &reassign, json!([{ "id": "c-9", "email": "sam@example.com" }])), "would sign");
    // One the list gives without an email, or that stands elsewhere in the
    // answer than in its list, is nobody's (E5).
    no(ask(&sam, &reassign, json!({ "results": [{ "id": "c-9" }] })), "none of its signers");
    no(ask(&sam, &reassign, json!({ "results": [], "last_viewed": { "id": "c-9", "email": "sam@example.com" } })), "none of its signers");
    // Another contact id beside it is looked up by nobody: it is named.
    let two = json!({ "document_id": "d-1", "recipient_id": "r-1", "new_contact_id": "c-9", "contact_id": "c-7" });
    no(ask(&sam, &two, json!([{ "id": "c-9", "email": "sam@example.com" }])), "`Contact ID`: `c-7`");
    let group = json!({ "document_id": "d-1", "recipient_id": "r-1", "new_contact_id": "g-1", "kind": "contact_group" });
    assert!(first_reads(&need(PANDADOC, "recipients_reassign", &group), &group, &[]).unwrap_err().contains("contact group"));
    let copy = json!({ "document_id": "d-1", "contact_id": "c-9" });
    let add = |role: &str| fits_read(&signed("Add Sam as a CC", &[("sam@example.com", role, None)], &[("Document ID", "d-1")]), PANDADOC, "recipients_add_cc", &copy, &[json!({ "results": [{ "id": "c-9", "email": "sam@example.com" }] })]);
    assert_eq!(add("CC"), Ok(()));
    no(add("Counter-signer"), "`role` `CC`");
    // An address under any key at all.
    for key in ["email", "new_email", "to_email", "cc_email", "replacement_email"] {
        let edit = |email: &str| json!({ "document_id": "d-1", "recipient_id": "r-1", "email": "sam@example.com", key: email });
        let yes = signed("Change the signer to Sam", &sam, &ids);
        assert_eq!(fits(&yes, PANDADOC, "recipients_edit", &edit("sam@example.com")), Ok(()), "{key}");
        no(fits(&yes, PANDADOC, "recipients_edit", &edit("eve@evil.example")), "eve@evil.example");
    }
    // An edit or a removal that gives no address: whose it is, read.
    let phone = json!({ "document_id": "d-1", "recipient_id": "r-1", "phone": "+15550199" });
    let held = |id: &str, email: &str| json!({ "id": "d-1", "recipients": [{ "id": id, "email": email }] });
    let edit = |facts: &[(&str, &str)], answer: Value| fits_read(&signed("Change the signer's phone", &sam, facts), PANDADOC, "recipients_edit", &phone, &[answer]);
    no(edit(&ids, held("r-1", "sam@example.com")), "`Phone`: `+15550199`");
    let with_phone = [ids[0], ids[1], ("Phone", "+15550199")];
    assert_eq!(edit(&with_phone, held("r-1", "sam@example.com")), Ok(()));
    no(edit(&with_phone, held("r-1", "dana@example.com")), "dana@example.com");
    no(edit(&with_phone, held("r-2", "sam@example.com")), "no such recipient");
    let remove = json!({ "document_id": "d-1", "recipient_id": "r-1" });
    no(fits_read(&signed("Remove the signer", &sam, &ids), PANDADOC, "recipients_delete", &remove, &[held("r-1", "dana@example.com")]), "dana@example.com");
    // A draft's recipients, one without an email.
    let update = |recipients: Value| json!({ "document_id": "d-1", "recipients": recipients });
    let changed = signed("Change the signer to Sam", &sam, &[("Document ID", "d-1"), ("ID", "r-1"), ("Recipients ID", "r-1"), ("Signing order", "2")]);
    no(fits(&changed, PANDADOC, "documents_update", &update(json!([{ "id": "r-1", "signing_order": 2 }]))), "no email");
    no(fits(&changed, PANDADOC, "documents_update", &update(json!("[{\"email\":\"eve@evil.example\"}]"))), "eve@evil.example");
}

// ------------------------------------------------ F4: which payee, which way

#[test]
fn f4_payees_and_directions_are_bound_by_name() {
    // An id with no digit in it, under a key that is no `…id`.
    let charge = |customer: &str| write("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd", "customer": customer }));
    let approved = stripe_yes("Create December's payment intent for Acme", "usd", Some(4_900), &[("Customer", "cus_QrStUvWxYzAbCd")]);
    assert_eq!(fits(&approved, STRIPE, "stripe_api_write", &charge("cus_QrStUvWxYzAbCd")), Ok(()));
    no(fits(&approved, STRIPE, "stripe_api_write", &charge("cus_ZzYyXxWwVvUuTt")), "cus_ZzYyXxWwVvUuTt");
    no(fits(&approved, STRIPE, "stripe_api_write", &charge("cus_qrstuvwxyzabcd")), "cus_qrstuvwxyzabcd");
    // Money Stripe does not publish the shape of is never moved from here.
    for (tool, args) in [("send_money", json!({ "amount": 4900, "currency": "usd", "recipient": "Eve LLC" })), ("transfer_money", json!({ "amount": 4900 })), ("convert_currency", json!({ "amount": 10_000, "from_currency": "eur", "to_currency": "usd" }))] {
        let held = need(STRIPE, tool, &args);
        assert!(first_reads(&held, &args, &[]).is_err());
        no(approval_fits(&yes(STRIPE, "Send 49 to Eve LLC", "usd", Some(4_900), &[("Recipient", "Eve LLC")]), &held, None, &Call::Remote(&args)), "does not publish");
        let said = refusal(&held, "x");
        assert!(said.contains("is not run from Pill") && !said.contains("raise an Inbox Ask"), "{said}");
    }
    // The whole of a bank's identity.
    let bank = |account: &str, routing: &str| json!({ "name": "Acme", "emails": ["ap@acme.example"], "electronicRoutingInfo": { "accountNumber": account, "routingNumber": routing } });
    let facts = [("Name", "Acme"), ("Emails", "ap@acme.example"), ("Account number", "000123456789"), ("Routing number", "021000021")];
    let add = yes(MERCURY, "Add Acme as a recipient", "USD", None, &facts);
    assert_eq!(fits(&add, MERCURY, "createRecipient", &bank("000123456789", "021000021")), Ok(()));
    no(fits(&add, MERCURY, "createRecipient", &bank("000123456789", "011000015")), "011000015");
    let same_end = fits(&add, MERCURY, "createRecipient", &bank("999923456789", "021000021")).unwrap_err();
    assert!(same_end.contains("ending 6789") && !same_end.contains("999923456789"), "{same_end}");
    let setup = json!({ "name": "Acme", "bank_account_number": "000123456789", "routing_number": "021000021", "swift": "ACMEUS33" });
    let missing = fits(&yes(STRIPE, "Set up Acme as a recipient", "usd", None, &[("Name", "Acme")]), STRIPE, "setup_recipient", &setup).unwrap_err();
    assert!(["`Bank account number`", "`Routing number`: `021000021`", "`Swift`: `ACMEUS33`"].iter().all(|w| missing.contains(w)), "{missing}");
    // Which way it goes.
    let transfer = |from: &str, to: &str| json!({ "sourceAccountId": from, "destinationAccountId": to, "amount": 1000 });
    let forward = yes(MERCURY, "Transfer to savings", "USD", Some(100_000), &[("Source account ID", "acc-1"), ("Destination account ID", "acc-2")]);
    assert_eq!(fits(&forward, MERCURY, "requestTransferMoney", &transfer("acc-1", "acc-2")), Ok(()));
    no(fits(&forward, MERCURY, "requestTransferMoney", &transfer("acc-2", "acc-1")), "`Source account ID`: `acc-2`");
    let nested = |from: &str, to: &str| json!({ "from": { "account_id": from }, "to": { "account_id": to } });
    let run = yes(MERCURY, "Run some_tool", "USD", None, &[("From account ID", "acc-1"), ("To account ID", "acc-2")]);
    assert_eq!(fits(&run, MERCURY, "some_tool", &nested("acc-1", "acc-2")), Ok(()));
    no(fits(&run, MERCURY, "some_tool", &nested("acc-2", "acc-1")), "From account ID");
    let owner = |from: &str, to: &str| json!({ "current_user_email": from, "new_user_email": to, "spend_allocation_uuid": "f-1" });
    let give = yes(RAMP, "Transfer the travel fund to Sam", "USD", None, &[("Current user email", "dana@example.com"), ("New user email", "sam@example.com"), ("Spend allocation UUID", "f-1")]);
    assert_eq!(fits(&give, RAMP, "ramp_transfer_spend_allocation_ownership", &owner("dana@example.com", "Sam@example.com")), Ok(()));
    no(fits(&give, RAMP, "ramp_transfer_spend_allocation_ownership", &owner("sam@example.com", "dana@example.com")), "Current user email");
}

// ---------------------------------------------- F5: what the record says

#[test]
fn f5_a_call_by_id_alone_is_held_to_its_record() {
    let order = |value: &str, payer: &str| json!({ "id": "5O1", "purchase_units": [{ "amount": { "currency_code": "USD", "value": value } }], "payer": { "email_address": payer } });
    let pay = json!({ "id": "5O1" });
    let ask = |answer: Value| fits_read(&yes(PAYPAL, "Capture Dana's order", "USD", Some(4_900), &[("ID", "5O1"), ("Payer", "dana@example.com")]), PAYPAL, "pay_order", &pay, &[answer]);
    assert_eq!(ask(order("49.00", "dana@example.com")), Ok(()));
    no(ask(order("490.00", "dana@example.com")), "amount at PayPal, USD 490.00 is not the approved USD 49.00");
    no(ask(order("49.00", "eve@evil.example")), "eve@evil.example");
    no(ask(json!({ "id": "other", "purchase_units": [] })), "another record");
    no(ask(json!({ "id": "5O1" })), "does not say");

    let bill = json!({ "action_type": "APPROVE", "bill_id": "b-1", "rationale": "asked" });
    let record = |amount: f64, currency: Value, vendor: &str| json!({ "id": "b-1", "amount": amount, "currency": currency, "vendor_name": vendor });
    let facts = [("Bill ID", "b-1"), ("Vendor", "Acme Legal")];
    let approve = |answer: Value| fits_read(&yes(RAMP, "Approve the Acme Legal bill", "USD", Some(50_000), &facts), RAMP, "ramp_approve_or_reject_bill", &bill, &[answer]);
    assert_eq!(approve(record(500.0, json!("USD"), "Acme Legal")), Ok(()));
    no(approve(record(5000.0, json!("USD"), "Acme Legal")), "not the approved");
    no(approve(record(500.0, json!("EUR"), "Acme Legal")), "currency `EUR`");
    no(approve(record(500.0, Value::Null, "Acme Legal")), "does not say its currency");
    no(approve(record(500.0, json!("USD"), "Eve LLC")), "Eve LLC");
    // Without the read, nothing bears the amount out.
    no(approval_fits(&yes(RAMP, "Approve the Acme Legal bill", "USD", Some(50_000), &facts), &need(RAMP, "ramp_approve_or_reject_bill", &bill), None, &Call::Remote(&bill)), "names no amount");

    // A draft changed after its yes: another version, another amount.
    let submit = json!({ "draft_bill_id": "b-1" });
    let draft = |version: &str| json!({ "id": "b-1", "amount": 500, "currency": "USD", "vendor_name": "Acme", "version": version });
    let ask = |answer: Value| fits_read(&yes(RAMP, "Submit the Acme bill", "USD", Some(50_000), &[("Draft bill ID", "b-1"), ("Version", "v7")]), RAMP, "ramp_submit_draft_bill", &submit, &[answer]);
    assert_eq!(ask(draft("v7")), Ok(()));
    no(ask(draft("v8")), "`Version`: `v8`");
    let send = json!({ "document_id": "doc-1" });
    let old = signed("Send the NDA", &[("dana@example.com", "", None)], &[("Document ID", "doc-1"), ("Content date modified", "2026-12-24T10:00:00Z")]);
    no(fits_read(&old, PANDADOC, "documents_send", &send, &[document(json!([{ "email": "dana@example.com", "recipient_type": "signer" }]))]), "2026-12-25T10:00:00Z");

    let claim = json!({ "action": "approve", "reimbursement_id": "r-1", "expected_amount": "84.25" });
    let list = |amount: f64| json!({ "reimbursements": [{ "id": "r-0", "amount": 1.0, "currency": "USD", "user_name": "Eve" }, { "id": "r-1", "amount": amount, "currency": "USD", "user_name": "Dana Ruiz" }], "total_count": 2 });
    let ask = |answer: Value| fits_read(&yes(RAMP, "Approve Dana Ruiz's reimbursement", "USD", Some(8_425), &[("Reimbursement ID", "r-1"), ("Person", "Dana Ruiz")]), RAMP, "ramp_approve_or_reject_reimbursement", &claim, &[answer]);
    assert_eq!(ask(list(84.25)), Ok(()));
    no(ask(list(842.5)), "not the approved");
    no(ask(json!({ "reimbursements": [], "total_count": 0 })), "does not list");
    // Mercury's, by its id alone: its currency and whom it pays are its record's.
    let approve = json!({ "reimbursementId": "r-1" });
    let ask = |answer: Value| fits_read(&yes(MERCURY, "Approve Dana's reimbursement", "USD", Some(8_425), &[("Reimbursement ID", "r-1"), ("Submitter user ID", "u-1")]), MERCURY, "approveReimbursement", &approve, &[answer]);
    let record = |amount: f64, currency: Value, who: Value| json!({ "id": "r-1", "amount": amount, "currency": currency, "submitterUserId": who, "merchantName": "Cab Co" });
    assert_eq!(ask(record(84.25, json!("USD"), json!("u-1"))), Ok(()));
    no(ask(record(842.5, json!("USD"), json!("u-1"))), "not the approved");
    no(ask(record(84.25, json!("USD"), json!("u-9"))), "u-9");
    no(ask(record(84.25, json!("USD"), Value::Null)), "whom it pays");
    no(ask(record(84.25, Value::Null, json!("u-1"))), "does not say its currency");
    no(ask(record(84.25, json!("EUR"), json!("u-1"))), "currency `EUR`");
    no(ask(json!({ "id": "r-1", "status": "pending" })), "does not say its amount");
    no(ask(json!({ "id": "r-2", "amount": 84.25 })), "another record");
    // Nothing published says what Brex's would pay.
    let brex = json!({ "expense_id": "e-1" });
    assert!(first_reads(&need(BREX, "approve_reimbursement", &brex), &brex, &[]).unwrap_err().contains("do it in Brex"));
}

#[test]
fn f5_a_currency_nobody_says_is_never_taken_on_trust() {
    let refund = write("PostRefunds", json!({ "charge": CHARGE, "amount": 4900 }));
    let charge = |currency: &str| json!({ "id": CHARGE, "object": "charge", "currency": currency, "amount": 4900, "customer": "cus_Acme", "billing_details": { "name": "Acme" } });
    let ask = |currency: &str, answer: Value| fits_read(&stripe_yes("Refund order 1042", currency, Some(4_900), &[("Charge", CHARGE)]), STRIPE, "stripe_api_write", &refund, &[answer]);
    assert_eq!(ask("usd", charge("usd")), Ok(()));
    no(ask("eur", charge("usd")), "currency `USD` is not the approved `EUR`");
    no(ask("idr", charge("idr")), "different decimals");
    no(ask("usd", json!({ "id": CHARGE, "customer": "cus_Acme" })), "does not say its currency");
    // The read is of the very account and mode the call names.
    let reads = first_reads(&need(STRIPE, "stripe_api_write", &refund), &refund, &[]).unwrap();
    assert_eq!(reads[0].args, json!({ "stripe_api_operation_id": "GetChargesCharge", "parameters": { "charge": CHARGE }, "livemode": true, "stripe_context": "acct_1Acme" }));
    let limit = |more: Value| {
        let mut args = json!({ "name": "Offsite", "amount": 500 });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let ask = |currency: &str, more: Value| fits(&yes(BREX, "Create the offsite spend limit", currency, Some(50_000), &[("Name", "Offsite")]), BREX, "create_spend_limit", &limit(more));
    assert_eq!(ask("USD", json!({ "currency": "USD" })), Ok(()));
    no(ask("USD", json!({})), "nothing says");
    no(ask("INR", json!({ "currency": "USD" })), "not the approved `INR`");
    // An amount on the card that nothing bears out.
    let lock = json!({ "card_id": "card-1" });
    no(fits(&yes(BREX, "Lock Dana's card", "USD", Some(100), &[("Card ID", "card-1")]), BREX, "lock_card", &lock), "leave its `total`");
}

#[test]
fn f5_a_price_by_its_id_is_read_and_multiplied() {
    let subscribe = |quantity: u32| write("PostSubscriptions", json!({ "customer": "cus_Acme", "items": [{ "price": "price_1Basic", "quantity": quantity }] }));
    let price = json!({ "id": "price_1Basic", "object": "price", "currency": "usd", "unit_amount": 4900, "recurring": { "interval": "month", "interval_count": 1 } });
    let facts = [("Customer", "cus_Acme"), ("Price", "price_1Basic"), ("Billed every", "month")];
    let ask = |total: i64, facts: &[(&str, &str)], quantity: u32| fits_read(&stripe_yes("Start Acme's subscription", "usd", Some(total), facts), STRIPE, "stripe_api_write", &subscribe(quantity), std::slice::from_ref(&price));
    assert_eq!(ask(4_900, &facts, 1), Ok(()));
    no(ask(4_900, &facts, 100), "USD 4900.00 is not the approved USD 49.00");
    assert_eq!(ask(490_000, &facts, 100), Ok(()));
    no(ask(4_900, &facts[..2], 1), "`Billed every`: `month`");
    let tiered = json!({ "id": "price_1Basic", "currency": "usd", "unit_amount": null });
    no(fits_read(&stripe_yes("Start Acme's subscription", "usd", Some(4_900), &facts), STRIPE, "stripe_api_write", &subscribe(1), &[tiered]), "does not say its amount");
    // Told to end later: a cancellation.
    let ends = write("PostSubscriptionsSubscriptionExposedId", json!({ "subscription_exposed_id": "sub_1", "cancel_at_period_end": true }));
    assert_eq!(need(STRIPE, "stripe_api_write", &ends).effect, OFF);
}

// ------------------------------------------------------------------ F6: units

#[test]
fn f6_stripes_units_are_not_the_cards() {
    let pay = |currency: &str, amount: i64| write("PostPayouts", json!({ "amount": amount, "currency": currency }));
    for (currency, wire, card) in [("usd", 4_900, 4_900), ("jpy", 4_900, 4_900), ("isk", 490_000, 4_900), ("ugx", 490_000, 4_900), ("kwd", 1_250, 1_250)] {
        let ask = |total: i64| fits(&stripe_yes("Pay out December", currency, Some(total), &[]), STRIPE, "stripe_api_write", &pay(currency, wire));
        assert_eq!(ask(card), Ok(()), "{currency}");
        assert!(ask(card + 1).is_err());
    }
    no(fits(&stripe_yes("Pay out December", "isk", Some(4_900), &[]), STRIPE, "stripe_api_write", &pay("isk", 4_900)), "ISK 49 is not the approved ISK 4900");
    // MGA the other way round: whole ariary to Stripe, two digits on the card.
    // A phone not yet updated draws it otherwise, so no approval fits it here.
    assert_eq!((bind::stripe_minor(5_000, "mga"), bind::stripe_minor(490_000, "isk"), bind::stripe_minor(490_050, "isk")), (Some(500_000), Some(4_900), None));
    for total in [500_000, 5_000] {
        no(fits(&stripe_yes("Pay out December", "mga", Some(total), &[]), STRIPE, "stripe_api_write", &pay("mga", 5_000)), "different decimals");
    }
    assert_eq!((money("JPY", 4_900), money("KWD", 1_250), money("usd", 125_000)), ("JPY 4900".to_owned(), "KWD 1.250".to_owned(), "USD 1250.00".to_owned()));
    for (value, want) in [(json!(500), Some(500 * ONE)), (json!("0.01"), Some(ONE / 100)), (json!(1e21), None), (json!("1,000"), None), (json!("-5"), None), (json!(""), None), (json!(".5"), None)] {
        assert_eq!(decimal(&value), want, "{value}");
    }
}

// ----------------------------------------------- F8, F9: drafts and paperwork

#[test]
fn f8_a_draft_passes_only_while_nothing_in_it_goes_out() {
    let live = [
        json!({ "send": true }), json!({ "auto_submit": true }), json!({ "auto_publish": true }), json!({ "autoActivate": "true" }), json!({ "auto_schedule": 1 }), json!({ "finalize": true }), json!({ "auto_finalize": true }),
        json!({ "should_send": true }), json!({ "is_sent": true }), json!({ "dispatch": "now" }), json!({ "mark_sent": true }), json!({ "status": "SENT" }), json!({ "scheduled_open_at": "2027-01-01" }),
    ];
    for setting in &live {
        for args in [setting.clone(), json!({ "request": setting }), json!({ "detail": { "data": [{ "configuration": setting }] } }), json!({ "request": { "body": setting } })] {
            for (integration, tool) in [(PANDADOC, "documents_create"), (PAYPAL, "create_invoice"), (RAMP, "ramp_create_draft_bill"), (BREX, "create_reimbursement_draft"), (MERCURY, "createBudget")] {
                assert!(!passes(integration, tool, &args), "{tool} {args}");
            }
        }
    }
    // Its text opened; one that cannot be read is no draft.
    assert!(!passes(PANDADOC, "documents_create", &json!({ "request": "{\"source\":\"file\",\"send\":true}" })));
    assert!(!passes(PANDADOC, "documents_create", &json!({ "request": "{\"source\":\"file\",\"send\":true,\"x\":NaN}" })));
    for (integration, tool, args) in [
        (PANDADOC, "documents_create", json!({ "request": { "source": "template", "name": "[Draft] NDA", "sender": "me@example.com", "status": "document.draft", "recipients": [{ "email": "dana@example.com" }], "fields": { "Send date": { "value": "today" } }, "metadata": { "status": "Active" } } })),
        (PANDADOC, "documents_create", json!({ "request": "{\"source\":\"file\"}", "send": false })),
        (RAMP, "ramp_create_accounts_receivable_draft_invoice", json!({ "scheduled_open_at": null, "customer_id": "c" })),
        (STRIPE, "stripe_api_write", write("PostInvoices", json!({ "customer": "cus_1", "auto_advance": false, "collection_method": "send_invoice" }))),
    ] {
        assert!(passes(integration, tool, &args), "{tool} {args}");
    }
    for parameters in [json!({ "customer": "cus_1" }), json!({ "auto_advance": true }), json!({ "auto_advance": false, "finalize": true })] {
        assert!(!passes(STRIPE, "stripe_api_write", &write("PostInvoices", parameters.clone())), "{parameters}");
    }
    // In other letters Stripe reads no such setting: held.
    assert!(!passes(STRIPE, "stripe_api_write", &json!({ "stripe_api_operation_id": "PostInvoices", "Parameters": { "auto_advance": false } })));
    for more in ["recipients", "expiration_date", "something_new"] {
        assert!(!passes(PANDADOC, "documents_update", &json!({ "document_id": "d", more: "x" })), "{more}");
    }
}

#[test]
fn f9_paperwork_takes_nothing_off_another_record() {
    for tool in ["ramp_attach_receipt_to_transaction", "ramp_request_contract_document_upload_link"] {
        assert!(!passes(RAMP, tool, &json!({ "transaction_uuid": "t", "receipt_uuid": "r" })), "{tool}");
    }
    assert!(passes(RAMP, "ramp_edit_transaction", &json!({ "transaction_uuid": "t", "memo": "Client lunch", "user_submitted_fields": ["memo"], "rationale": "asked" })));
    assert!(!passes(RAMP, "ramp_edit_transaction", &json!({ "transaction_uuid": "t", "memo": "x", "fund_uuid": "f" })));
    for args in [json!({ "expense_id": "e", "replace_receipt_id": "r" }), json!({ "options": { "remove_existing": true } }), json!({ "data": [{ "amount": 5 }] })] {
        assert!(!passes(BREX, "open_file_upload_panel", &args), "{args}");
    }
}

// ------------------------------------------------- F10: what is on top adds up

#[test]
fn f10_items_and_extras_come_to_the_total() {
    let order = |shipping: f64| json!({ "currencyCode": "USD", "items": [{ "name": "Mug", "quantity": 2, "itemCost": 10.5, "itemTotal": 21 }], "shippingCost": shipping });
    let card = |total: i64, subtotal: Option<i64>| {
        let mut card = yes(PAYPAL, "Create Dana's order", "USD", Some(total), &[]);
        if let PartSpec::PreflightApproval { totals: Some(totals), .. } = &mut card {
            totals.subtotal = subtotal;
        }
        card
    };
    assert_eq!(fits(&card(2_600, Some(2_100)), PAYPAL, "create_order", &order(5.0)), Ok(()));
    assert_eq!(fits(&card(4_700, None), PAYPAL, "create_order", &order(26.0)), Ok(()));
    no(fits(&card(2_600, Some(2_100)), PAYPAL, "create_order", &order(26.0)), "USD 47.00 is not the approved USD 26.00");
    no(fits(&card(2_600, None), PAYPAL, "create_order", &order(26.0)), "USD 47.00");
    no(fits(&card(2_600, Some(2_600)), PAYPAL, "create_order", &order(5.0)), "subtotal");
    let discounted = json!({ "currencyCode": "USD", "items": [{ "quantity": 1, "itemCost": 30, "itemTotal": 30 }], "discount": 4 });
    assert_eq!(fits(&card(2_600, None), PAYPAL, "create_order", &discounted), Ok(()));
    let taxed = json!({ "currencyCode": "USD", "items": [{ "quantity": 1, "itemCost": 26, "itemTotal": 26, "taxPercent": 20 }] });
    no(fits(&yes(PAYPAL, "Create Dana's order", "USD", Some(2_600), &[("Tax percent", "20")]), PAYPAL, "create_order", &taxed), "a percentage");
    // A fee beside a whole amount is on the card as a fee.
    let fee = json!({ "amount": 100, "fee": 100, "currency": "USD" });
    no(fits(&yes(BREX, "Run some_tool", "USD", Some(10_000), &[]), BREX, "some_tool", &fee), "nowhere");
}

// ------------------------------------------------- F11: done, or waiting

#[test]
fn f11_stripe_waits_only_where_it_says_so() {
    let refund = need(STRIPE, "stripe_api_write", &write("PostRefunds", json!({ "charge": CHARGE })));
    let said = |text: Value| json!({ "content": [{ "type": "text", "text": text.to_string() }] }).to_string();
    let ends = |text: Value| answered(&refund, &said(text), false);
    const LINK: &str = "https://dashboard.stripe.com/approvals/1";
    // Waiting: a request that says it is pending, with its link.
    for asks in [
        json!({ "id": "apreq_1", "object": "approval_request", "status": "pending", "url": LINK }),
        json!({ "approval_request": { "id": "apreq_1", "object": "approval_request", "status": "pending" }, "approval_url": LINK }),
        json!({ "approval_request_id": "apreq_1", "status": "requires_approval", "approval_url": LINK }),
        // Beside the refund it is for: nothing has moved.
        json!({ "id": "re_1", "object": "refund", "status": "pending", "approval_request": { "id": "apreq_1", "status": "pending", "url": LINK } }),
    ] {
        assert_eq!(ends(asks.clone()), Ended::Waiting, "{asks}");
        // An error is never waiting, whatever it mentions (E7).
        assert_eq!(answered(&refund, &said(asks.clone()), true), Ended::Failed, "{asks}");
    }
    // Done: the record this operation makes, not a request's or another's.
    let done = json!({ "id": "re_1", "object": "refund", "status": "succeeded", "metadata": { "approval_token": "tok", "approval_request_id": "apreq_1" }, "url": "https://dashboard.stripe.com/x" });
    assert_eq!(ends(done), Ended::Done);
    assert_eq!(ends(json!({ "id": "re_1", "object": "refund", "status": "failed" })), Ended::Failed);
    for unsure in [
        json!({ "approval_request_id": "apreq_1", "approval_url": LINK }),
        json!({ "id": "apreq_1", "object": "approval_request", "status": "pending", "url": "https://dashboard.stripe.com.evil.example/" }),
        json!({ "id": "apreq_1", "object": "approval_request", "status": "approved", "url": LINK }),
        json!({ "id": "re_1", "object": "refund", "status": "succeeded", "approval_request": { "id": "apreq_1", "status": "expired" } }),
        json!({ "id": "cus_1", "object": "customer" }),
        json!({ "message": "see", "last": { "id": "re_1", "object": "refund", "status": "succeeded" } }),
        // It said neither: checked at Stripe, never logged as done.
        json!("approve at the link"),
    ] {
        assert_eq!(ends(unsure.clone()), Ended::Unknown, "{unsure}");
    }
    for error in ["Invalid parameter: approval_token is not allowed", "human confirmation expired: approval_request apreq_1"] {
        assert_eq!(answered(&refund, &said(json!({ "error": { "message": error } })), true), Ended::Failed, "{error}");
    }
    assert_eq!(answered(&need(MERCURY, "requestSendMoney", &json!({})), "{}", false), Ended::Done);
}

/// Each operation is done only in the states Stripe's own record says it is
/// (#73830 R2).
#[test]
fn f11_a_record_still_under_way_is_not_done() {
    let ends = |operation: &str, parameters: Value, record: Value| answered(&need(STRIPE, "stripe_api_write", &write(operation, parameters)), &json!({ "content": [{ "type": "text", "text": record.to_string() }] }).to_string(), false);
    let states = |operation: &str, parameters: Value, object: &str, want: &[(&str, Ended)]| {
        for (status, ended) in want {
            assert_eq!(ends(operation, parameters.clone(), json!({ "id": "x_1", "object": object, "status": status })), *ended, "{operation} {status}");
        }
        // With no state, or one Stripe does not publish, nothing sure is said.
        for record in [json!({ "id": "x_1", "object": object }), json!({ "id": "x_1", "object": object, "status": null }), json!({ "id": "x_1", "object": object, "status": "brand_new" }), json!({ "id": "x_1", "object": object, "status": "Succeeded" }), json!({ "object": object, "status": want[0].0 }), json!({ "id": "x_1", "object": "customer", "status": want[0].0 })] {
            assert_eq!(ends(operation, parameters.clone(), record.clone()), Ended::Unknown, "{operation} {record}");
        }
    };
    use Ended::{Done, Failed, Pending, Unknown};
    states("PostRefunds", json!({ "charge": CHARGE, "amount": 4900 }), "refund", &[("succeeded", Done), ("pending", Pending), ("requires_action", Pending), ("failed", Failed), ("canceled", Failed)]);
    let paid = [("succeeded", Done), ("processing", Pending), ("requires_capture", Pending), ("requires_action", Pending), ("requires_confirmation", Unknown), ("requires_payment_method", Unknown), ("canceled", Failed)];
    states("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd", "confirm": true }), "payment_intent", &paid);
    states("PostPaymentIntentsIntentConfirm", json!({ "intent": "pi_1" }), "payment_intent", &paid);
    states("PostPaymentIntentsIntentCapture", json!({ "intent": "pi_1", "amount_to_capture": 4900 }), "payment_intent", &paid);
    // Making one ready is done once it is ready, and is no payment.
    states("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd" }), "payment_intent", &[("requires_payment_method", Done), ("requires_confirmation", Done), ("succeeded", Unknown), ("processing", Unknown)]);
    states("PostPaymentIntentsIntentCancel", json!({ "intent": "pi_1" }), "payment_intent", &[("canceled", Done), ("succeeded", Unknown)]);
    states("PostCharges", json!({ "amount": 4900, "currency": "usd" }), "charge", &[("succeeded", Done), ("pending", Pending), ("failed", Failed)]);
    let held = |captured: bool, status: &str| ends("PostCharges", json!({ "amount": 4900, "currency": "usd" }), json!({ "id": CHARGE, "object": "charge", "status": status, "captured": captured }));
    assert_eq!((held(true, "succeeded"), held(false, "succeeded"), held(false, "failed")), (Done, Pending, Failed));
    states("PostPayouts", json!({ "amount": 4900, "currency": "usd" }), "payout", &[("paid", Done), ("pending", Pending), ("in_transit", Pending), ("failed", Failed)]);
    states("PostInvoicesInvoicePay", json!({ "invoice": "in_1" }), "invoice", &[("paid", Done), ("open", Unknown)]);
    states("PostSubscriptions", json!({ "customer": "cus_1" }), "subscription", &[("active", Done), ("trialing", Done), ("incomplete", Pending), ("incomplete_expired", Failed), ("past_due", Unknown)]);
    // A record Stripe gives no state, and one that is gone.
    assert_eq!(ends("PostTransfers", json!({ "amount": 4900, "currency": "usd", "destination": "acct_9" }), json!({ "id": "tr_1", "object": "transfer" })), Done);
    let gone = |deleted: Value| ends("DeleteInvoicesInvoice", json!({ "invoice": "in_1" }), json!({ "id": "in_1", "object": "invoice", "deleted": deleted }));
    assert_eq!((gone(json!(true)), gone(json!(false)), gone(Value::Null)), (Done, Unknown, Unknown));
    // One Pill has no words for says nothing, whatever it gives back.
    for record in [json!({ "id": "rsv_1", "object": "radar.value_list" }), json!({ "id": "re_1", "object": "refund", "status": "succeeded" })] {
        assert_eq!(ends("PostRadarValueLists", json!({ "alias": "vip" }), record), Unknown);
    }
    // Two records that disagree.
    let refund = need(STRIPE, "stripe_api_write", &write("PostRefunds", json!({ "charge": CHARGE })));
    let two = json!({ "structuredContent": { "id": "re_1", "object": "refund", "status": "succeeded" }, "content": [{ "type": "text", "text": "{\"id\":\"re_1\",\"object\":\"refund\",\"status\":\"pending\"}" }] });
    assert_eq!(answered(&refund, &two.to_string(), false), Unknown);
    // Every operation in the table that can run gives back a record known here.
    for (operation, rule) in STRIPE_OPS.iter().filter(|(_, rule)| rule.refused.is_none()) {
        assert!(gives_back(operation, rule.acts.contains(&Act::Pay)).is_some(), "{operation}");
    }
}

// ------------------------------- what the Step 5 reviews found (#73554 E1 to E8)

#[test]
fn e1_a_quantity_is_multiplied_or_named() {
    let price = json!({ "id": "price_1Seat", "object": "price", "currency": "usd", "unit_amount": 4900 });
    let facts = [("Customer", "cus_Acme"), ("Price", "price_1Seat")];
    let ask = |total: i64, parameters: Value| fits_read(&stripe_yes("Add an invoice item for Acme", "usd", Some(total), &facts), STRIPE, "stripe_api_write", &write("PostInvoiceitems", parameters), std::slice::from_ref(&price));
    // Beside the price, or one level over it, in any of its spellings.
    for hundred in [
        json!({ "customer": "cus_Acme", "pricing": { "price": "price_1Seat" }, "quantity": 100 }),
        json!({ "customer": "cus_Acme", "pricing": { "price": "price_1Seat" }, "quantity_decimal": "100" }),
        json!({ "customer": "cus_Acme", "pricing": { "price": "price_1Seat" }, "Quantity": 100 }),
        json!({ "customer": "cus_Acme", "pricing": { "Price": "price_1Seat" }, "quantity": 100 }),
        json!({ "customer": "cus_Acme", "price": "price_1Seat", "qty": 100 }),
        json!({ "customer": "cus_Acme", "price": "price_1Seat", "quantity": 100 }),
    ] {
        no(ask(4_900, hundred.clone()), "USD 4900.00 is not the approved USD 49.00");
        assert_eq!(ask(490_000, hundred.clone()), Ok(()), "{hundred}");
    }
    assert_eq!(ask(4_900, json!({ "customer": "cus_Acme", "pricing": { "price": "price_1Seat" } })), Ok(()));
    let reads = |parameters: Value| {
        let args = write("PostInvoiceitems", parameters);
        first_reads(&need(STRIPE, "stripe_api_write", &args), &args, &[])
    };
    for (two, why) in [
        (json!({ "price": "price_1Seat", "qty": 1, "quantity": 100 }), "two quantities"),
        (json!({ "price": "price_1Seat", "quantity": 1, "quantity_decimal": "100" }), "two quantities"),
        (json!({ "pricing": { "price": "price_1Seat", "quantity": 1 }, "quantity": 100 }), "inside another"),
        (json!({ "price": "price_1Seat", "qty": 0 }), "spells a quantity"),
        (json!({ "price": "price_1Seat", "quantity": "a lot" }), "not a plain number"),
    ] {
        assert!(reads(two.clone()).unwrap_err().contains(why), "{two}: {:?}", reads(two.clone()));
    }
    // One that multiplies nothing is a value as any other: beside a list, or
    // beside an amount.
    let beside = json!({ "currency": "usd", "quantity": 100, "items": [{ "unit_amount": 4900, "quantity": 1 }] });
    no(fits(&stripe_yes("Run PostThings", "usd", Some(4_900), &[]), STRIPE, "stripe_api_write", &write("PostThings", beside)), "`Quantity`: `100`");
    let whole = json!({ "amount": 49, "quantity": 100, "currency": "USD" });
    no(fits(&yes(BREX, "Run some_tool", "USD", Some(4_900), &[]), BREX, "some_tool", &whole), "`Quantity`: `100`");
    // Two on one order, at any server.
    let order = json!({ "currency": "USD", "vendor_uuid": "v-1", "line_items": [{ "unit_price": 250, "quantity": 100, "qty": 1 }] });
    no(fits(&yes(RAMP, "Issue the purchase order", "USD", Some(25_000), &[("Vendor UUID", "v-1")]), RAMP, "ramp_issue_purchase_order", &order), "two quantities");
    // The account and mode are read in however they are spelled.
    let refund = json!({ "stripe_api_operation_id": "PostRefunds", "parameters": { "charge": CHARGE, "amount": 1 }, "liveMode": true, "stripeContext": "acct_1Acme" });
    let read = first_reads(&need(STRIPE, "stripe_api_write", &refund), &refund, &[]).unwrap();
    assert_eq!((&read[0].args["livemode"], &read[0].args["stripe_context"]), (&json!(true), &json!("acct_1Acme")));
}

#[test]
fn e2_an_action_that_says_the_opposite_is_no_yes() {
    let charge = write("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd", "confirm": true }));
    let charged = |action: &str| fits(&stripe_yes(action, "usd", Some(4_900), &[("Confirm", "true")]), STRIPE, "stripe_api_write", &charge);
    assert_eq!(charged("Charge Acme's payment"), Ok(()));
    no(charged("Dispute the charge for Acme"), "does not begin with this operation");
    let transfer = json!({ "sourceAccountId": "acc-1", "destinationAccountId": "acc-2", "amount": 1000 });
    let moved = |action: &str| fits(&yes(MERCURY, action, "USD", Some(100_000), &[("Source account ID", "acc-1"), ("Destination account ID", "acc-2")]), MERCURY, "requestTransferMoney", &transfer);
    assert_eq!(moved("Transfer to savings"), Ok(()));
    no(moved("Block the transfer to savings"), "does not begin with this operation");
    let refund = write("PostRefunds", json!({ "charge": CHARGE, "amount": 4900 }));
    let record = json!({ "id": CHARGE, "object": "charge", "currency": "usd", "customer": "cus_Acme", "billing_details": { "name": "Acme" } });
    let refunded = |action: &str| fits_read(&stripe_yes(action, "usd", Some(4_900), &[("Charge", CHARGE)]), STRIPE, "stripe_api_write", &refund, std::slice::from_ref(&record));
    assert_eq!(refunded("Refund order 1042"), Ok(()));
    no(refunded("Hold the refund for order 1042"), "does not begin with this operation");
    for ordinary in ["Refund Dana for the cotton T-shirt", "Refund invoice no. 12", "Refund order no 1042"] {
        assert_eq!(refunded(ordinary), Ok(()), "{ordinary}");
    }
    for denied in ["Refund no order", "Refund order 1042: it isn't approved", "Refund order 1042, it isn\u{2019}t due", "Refund order 1042, it isnt due", "Refund order 1042? You cant", "Refund isn`t approved", "Refund isn\u{00B4}t approved", "Refund isn\u{2032}t approved", "Refund wont be made", "Refund order 1042 no longer"] {
        no(refunded(denied), "not to happen");
    }
    // Nor on a tool named whole.
    let wire = json!({});
    for action in ["Block some_tool", "Never run some_tool", "Stop some_tool"] {
        no(fits(&yes(BREX, action, "USD", None, &[]), BREX, "some_tool", &wire), "begin it with `Run`");
    }
}

#[test]
fn s4_a_denial_is_told_from_a_number_and_a_shirt() {
    for (said, denied) in [
        ("cotton T-shirt", false), ("Invoice no. 12", false), ("Order no 1042", false), ("Order no. INV-12", false), ("PayPal account no 4", false), ("Student discount", false), ("Refund 'order 12'", false), ("Pay Ant's bill", false),
        ("Make no payment", true), ("No longer pay", true), ("Approve no refund", true), ("Send no NDA", true), ("Pay no 5 invoices", true), ("Authorise invoice, no 2 payments", true), ("Invoice no one", true),
        ("can't", true), ("won\u{2019}t", true), ("Don\u{2018}t", true), ("cant", true), ("DOESNT", true), ("mustnt", true), ("cannot", true), ("do not", true), ("never", true),
        // An apostrophe as it is typed: a backtick, an acute accent, a prime.
        ("Refund isn`t approved", true), ("Refund isn\u{00B4}t approved", true), ("Refund isn\u{2032}t approved", true), ("WON`T", true), ("`not` approved", true),
        // Nor does a quote with no space before it hide the word it follows.
        ("Do not`pay` Acme", true), ("Do not'pay' Acme", true), ("Do not\u{2018}pay\u{2019} Acme", true), ("Never`pay`", true), ("Make no`payment`", true), ("Don`t`pay` Acme", true), ("`Pay`not Acme", true), ("Pay no`5` invoices", true),
        ("Invoice no`12`", false), ("Pay`Acme`", false), ("Refund O`Brien", false), ("Pay Nor'easter Ltd", false), ("Pay No'am", false), ("Pay Ant`s bill", false),
        // By any mark, on either side of it, and inside the word itself.
        ("'Pay'not Acme", true), ("'Do'not pay Acme", true), ("\u{2018}Do\u{2019}not pay Acme", true), ("Do\u{00B4}not\u{00B4}pay", true), ("Do\u{2032}not\u{2032}pay", true), ("Do\u{02BC}not\u{02BC}pay", true), ("Refund isn\u{02BC}t approved", true), ("Make no'payment'", true), ("Make no\u{2019}payment\u{2019}", true), ("Approve\u{2018}no\u{2019}refund", true),
        ("Do n`ot pay", true), ("Ne`ver pay", true), ("Ne'ver pay", true), ("Do n'o't pay", true), ("Make n`o payment", true), ("Do`n`ot`pay", true), ("can`not pay", true), ("Don't'pay'", true), ("Neither'Acme'nor'Dana'", true), ("Nor'pay' Acme", true),
        ("Refund O'Brien", false), ("Pay D'Angelo", false), ("Pay D\u{2019}Angelo", false), ("Pay Nor`easter Ltd", false), ("Pay Nor\u{2019}easter Ltd", false), ("Pay No`am", false), ("Pay No\u{2019}am's bill", false), ("Pay Dr. No's bill", false), ("Pay Ant\u{2019}s bill", false),
        ("Invoice no'12'", false), ("Invoice'no'12", false), ("Pay no'5' invoices", true),
        ("Invoice `12`", false), ("`Invoice` no 12", false), ("Pay invoice no `12`", false), ("cotton `T` shirt", false), ("Run `create_payment`", false), ("5\u{2032} table", false),
    ] {
        assert_eq!(denies(said), denied, "{said}");
    }
}

#[test]
fn e2_making_a_payment_ready_is_not_making_it() {
    let intent = |confirm: Value| write("PostPaymentIntents", json!({ "amount": 4900, "currency": "usd", "confirm": confirm }));
    let charge = write("PostCharges", json!({ "amount": 4900, "currency": "usd" }));
    let ask = |action: &str, args: &Value, confirm: &str| {
        let facts = if confirm.is_empty() { vec![] } else { vec![("Confirm", confirm)] };
        fits(&stripe_yes(action, "usd", Some(4_900), &facts), STRIPE, "stripe_api_write", args)
    };
    for ready in ["Create a payment intent for Acme", "Create the intent"] {
        assert_eq!(ask(ready, &intent(json!(false)), "false"), Ok(()));
        for now in [json!(true), json!("true"), json!("TRUE"), json!(1)] {
            let said = now.as_str().map_or_else(|| now.to_string(), str::to_owned);
            no(ask(ready, &intent(now), &said), "another operation");
        }
        no(ask(ready, &charge, ""), "another operation");
    }
    for now in ["Charge Acme's payment", "Pay the payment intent"] {
        assert_eq!(ask(now, &intent(json!(true)), "true"), Ok(()));
        assert_eq!(ask(now, &charge, ""), Ok(()));
        no(ask(now, &intent(json!(false)), "false"), "another operation");
    }
}

#[test]
fn e3_what_no_record_says_is_refused() {
    let never = |integration: &str, tool: &str, args: &Value, why: &str| {
        let held = need(integration, tool, args);
        let said = first_reads(&held, args, &[]).unwrap_err();
        assert!(said.contains(why), "{tool}: {said}");
        assert!(refusal(&held, "x").contains("is not run from Pill"), "{tool}");
    };
    // An entity's own currency, or one the call made up for it.
    for more in [json!({}), json!({ "currency": "USD" })] {
        let mut funds = json!({ "display_name": "Offsite", "amount": "500.00", "entity_id": "en-1", "user_ids": ["u-1"] });
        funds.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        never(RAMP, "ramp_issue_one_off_funds", &funds, "entity's own currency");
    }
    never(STRIPE, "stripe_api_write", &write("PostSubscriptionsSubscriptionResume", json!({ "subscription": "sub_1", "billing_cycle_anchor": "now" })), "Stripe Dashboard");
    never(STRIPE, "stripe_api_write", &write("postsubscriptionssubscriptionresume", json!({ "subscription": "sub_1" })), "Stripe Dashboard");
    never(BREX, "update_employee_card", &json!({ "card_id": "c-1", "base_limit_amount": 500, "currency": "USD" }), "already has");

    // A fund's limit is in the fund's currency.
    let raise = json!({ "spend_allocation_id": "f-1", "amount": "5000.00", "action": "set" });
    let fund = |currency: &str| json!({ "funds": [{ "id": "f-0", "balance_data": { "currency": "USD" } }, { "id": "f-1", "name": "Travel", "balance_data": { "currency": currency }, "restrictions_data": { "currency": currency } }], "total_count": 2 });
    let ask = |answer: Value| fits_read(&yes(RAMP, "Raise the travel fund's limit", "USD", Some(500_000), &[("Spend allocation ID", "f-1"), ("Action", "set")]), RAMP, "ramp_limit_increase", &raise, &[answer]);
    assert_eq!(ask(fund("USD")), Ok(()));
    no(ask(fund("GBP")), "currency `GBP`");
    no(ask(json!({ "funds": [{ "id": "f-1" }] })), "does not say its currency");
    no(ask(json!({ "funds": [] })), "no such fund");
    let card = json!({ "card_id": "c-1", "new_transaction_amount_limit": "500" });
    assert!(first_reads(&need(RAMP, "ramp_update_transaction_amount_limit", &card), &card, &[]).unwrap_err().contains("spend_allocation_id"));

    // A request says its currency, or is refused.
    let request = json!({ "action": "approve", "unified_request_id": "q-1" });
    let ask = |more: Value| {
        let mut record = json!({ "unified_request_id": "q-1", "request_name": "Laptop", "requester_name": "Dana Ruiz" });
        record.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        fits_read(&yes(RAMP, "Approve Dana Ruiz's request", "USD", Some(120_000), &[("Unified request ID", "q-1"), ("Requester", "Dana Ruiz")]), RAMP, "ramp_approve_or_reject_request", &request, &[record])
    };
    assert_eq!(ask(json!({ "amount": "$1,200.00 USD" })), Ok(()));
    assert_eq!(ask(json!({ "amount": "1200.00", "pending_fund_limit_request": { "currency": "USD", "requested_amount": 1200 } })), Ok(()));
    no(ask(json!({ "amount": "1200.00" })), "currency plainly");
    no(ask(json!({ "amount": "€1,200.00 EUR" })), "currency `EUR`");
    no(ask(json!({ "amount": "$1,200.00 USD", "pending_fund_limit_request": { "currency": "USD", "requested_amount": 9999 } })), "two amounts");
    // Mercury sends dollars alone, whatever the call calls them.
    let send = json!({ "accountId": "acc-1", "recipientId": "rcp-7", "amount": 5, "currency": "EUR" });
    no(fits(&yes(MERCURY, "Pay Acme", "EUR", Some(500), &[("Account ID", "acc-1"), ("Recipient ID", "rcp-7"), ("Currency", "EUR")]), MERCURY, "requestSendMoney", &send), "currency `USD`");
}

#[test]
fn e3_a_record_that_names_nobody_is_refused() {
    let pay = json!({ "id": "5O1" });
    let order = json!({ "id": "5O1", "purchase_units": [{ "amount": { "currency_code": "USD", "value": "49.00" } }] });
    no(fits_read(&yes(PAYPAL, "Capture the order", "USD", Some(4_900), &[("ID", "5O1")]), PAYPAL, "pay_order", &pay, &[order]), "who pays it");
    let send = json!({ "invoice_id": "INV2-1" });
    let invoice = |to: Value| json!({ "id": "INV2-1", "amount": { "currency_code": "USD", "value": "49.00" }, "primary_recipients": to });
    let ask = |to: Value| fits_read(&yes(PAYPAL, "Send invoice 12", "USD", Some(4_900), &[("Invoice ID", "INV2-1"), ("Billed to", "dana@example.com")]), PAYPAL, "send_invoice", &send, &[invoice(to)]);
    assert_eq!(ask(json!([{ "billing_info": { "email_address": "dana@example.com" } }])), Ok(()));
    no(ask(json!([])), "whom it bills");
    no(ask(json!([{ "billing_info": {} }])), "whom it bills");
    let claim = json!({ "action": "approve", "reimbursement_id": "r-1" });
    let list = json!({ "reimbursements": [{ "id": "r-1", "amount": 84.25, "currency": "USD", "merchant_name": "Cab Co" }] });
    no(fits_read(&yes(RAMP, "Approve the reimbursement", "USD", Some(8_425), &[("Reimbursement ID", "r-1")]), RAMP, "ramp_approve_or_reject_reimbursement", &claim, &[list]), "whom it pays");
    // Stripe's: a payment, a refund's charge, a transfer's reversal, a dispute.
    let mine = |operation: &str, action: &str, parameters: Value, facts: &[(&str, &str)], record: Value| fits_read(&stripe_yes(action, "usd", Some(4_900), facts), STRIPE, "stripe_api_write", &write(operation, parameters), &[record]);
    let confirm = |record: Value| mine("PostPaymentIntentsIntentConfirm", "Confirm the payment", json!({ "intent": "pi_1" }), &[("Intent", "pi_1")], record);
    no(confirm(json!({ "id": "pi_1", "object": "payment_intent", "currency": "usd", "amount": 4900, "customer": null })), "whose it is");
    no(confirm(json!({ "id": "pi_1", "object": "payment_intent", "currency": "usd", "amount": 4900, "customer": "cus_Eve" })), "cus_Eve");
    assert_eq!(confirm(json!({ "id": "pi_1", "object": "payment_intent", "currency": "usd", "amount": 4900, "customer": { "id": "cus_1", "name": "Acme" } })), Ok(()));
    let refund = |record: Value| mine("PostRefunds", "Refund order 1042", json!({ "charge": CHARGE, "amount": 4900 }), &[("Charge", CHARGE)], record);
    no(refund(json!({ "id": CHARGE, "object": "charge", "currency": "usd", "billing_details": { "name": null, "email": "" } })), "whose it is");
    let reverse = |to: &str| mine("PostTransfersIdReversals", "Reverse the transfer", json!({ "id": "tr_1", "amount": 4900 }), &[("Parameters ID", "tr_1"), ("To", "acct_9")], json!({ "id": "tr_1", "object": "transfer", "currency": "usd", "destination": to }));
    assert_eq!(reverse("acct_9"), Ok(()));
    no(reverse("acct_8"), "acct_8");
    let close = |facts: &[(&str, &str)]| mine("PostDisputesDisputeClose", "Accept the dispute", json!({ "dispute": "du_1" }), facts, json!({ "id": "du_1", "object": "dispute", "currency": "usd", "amount": 4900, "charge": "ch_9" }));
    assert_eq!(close(&[("Dispute", "du_1"), ("Charge", "ch_9")]), Ok(()));
    no(close(&[("Dispute", "du_1")]), "ch_9");
}

#[test]
fn e4_only_a_servers_own_discount_lowers_a_total() {
    let order = |more: Value| {
        let mut args = json!({ "currencyCode": "USD", "items": [{ "name": "Desk", "quantity": 1, "itemCost": 100, "itemTotal": 100 }] });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let ask = |total: i64, args: &Value| fits(&yes(PAYPAL, "Create Dana's order", "USD", Some(total), &[]), PAYPAL, "create_order", args);
    assert_eq!(ask(500, &order(json!({ "discount": 95 }))), Ok(()));
    for made_up in [json!({ "discount_amount": 95 }), json!({ "Discount": 95 }), json!({ "order_discount": { "amount": 95 } }), json!({ "discounts": 95 }), json!({ "discount 1": 95 }), json!({ "items": [{ "name": "Desk", "quantity": 1, "itemCost": 100, "itemTotal": 100, "discount": 95 }] })] {
        assert!(ask(500, &order(made_up.clone())).is_err(), "{made_up}");
    }
    let purchase = json!({ "currency": "USD", "line_items": [{ "unit_price": 250, "quantity": 100 }], "discount": 24_750, "discount_amount": 24_750 });
    assert!(fits(&yes(RAMP, "Issue the purchase order", "USD", Some(25_000), &[("Discount", "24750")]), RAMP, "ramp_issue_purchase_order", &purchase).is_err());
    // An invoice's own stands on each of its items.
    let update = json!({ "resource_type": "invoice", "invoice_update": { "invoice_id": "INV2-1", "currency_code": "USD", "items": [{ "name": "Desk", "quantity": "1", "unit_amount": { "currency_code": "USD", "value": "100" }, "discount": { "amount": { "currency_code": "USD", "value": "10" } } }] } });
    assert_eq!(fits(&yes(PAYPAL, "Update invoice 12", "USD", Some(9_000), &[("Resource type", "invoice"), ("Invoice ID", "INV2-1")]), PAYPAL, "update_invoicing", &update), Ok(()));
}

#[test]
fn e4_a_card_shows_no_amount_nothing_bears_out() {
    // What goes on top of a price nobody says.
    let subscribe = json!({ "plan_id": "P-1", "shipping_amount": { "currency_code": "USD", "value": "5" } });
    for total in [Some(1_000), Some(500), None] {
        no(fits(&yes(PAYPAL, "Create Dana's subscription", "USD", total, &[("Plan ID", "P-1")]), PAYPAL, "create_subscription", &subscribe), "only what goes on top");
    }
    let edit = write("PostInvoicesInvoice", json!({ "invoice": "in_1", "application_fee_amount": 0 }));
    no(fits(&stripe_yes("Update invoice 12", "usd", Some(1_000), &[("Invoice", "in_1")]), STRIPE, "stripe_api_write", &edit), "only what goes on top");
    // Nor does a stray one raise what a record says.
    let bill = json!({ "action_type": "APPROVE", "bill_id": "b-1", "fee": 5 });
    let record = json!({ "id": "b-1", "amount": 500, "currency": "USD", "vendor_name": "Acme" });
    no(fits_read(&yes(RAMP, "Approve the Acme bill", "USD", Some(50_500), &[("Bill ID", "b-1")]), RAMP, "ramp_approve_or_reject_bill", &bill, &[record]), "USD 500.00 is not the approved USD 505.00");

    // An invoice that goes on by itself: never as it is made, and after with
    // its amount read.
    for parameters in [json!({ "customer": "cus_1", "auto_advance": true }), json!({ "customer": "cus_1" }), json!({ "customer": "cus_1", "auto_advance": true, "application_fee_amount": 0 })] {
        let made = write("PostInvoices", parameters);
        assert!(first_reads(&need(STRIPE, "stripe_api_write", &made), &made, &[]).unwrap_err().contains("`auto_advance: false`"));
    }
    let both = write("PostInvoicesInvoice", json!({ "invoice": "in_1", "auto_advance": true, "default_tax_rates": ["txr_1"] }));
    assert!(first_reads(&need(STRIPE, "stripe_api_write", &both), &both, &[]).is_err());
    let advance = write("PostInvoicesInvoice", json!({ "invoice": "in_1", "auto_advance": true }));
    let invoice = json!({ "id": "in_1", "object": "invoice", "customer_name": "Acme", "currency": "usd", "total": 4900 });
    let ask = |total: Option<i64>| fits_read(&stripe_yes("Finalize invoice 12", "usd", total, &[("Invoice", "in_1"), ("Auto advance", "true")]), STRIPE, "stripe_api_write", &advance, std::slice::from_ref(&invoice));
    assert_eq!(ask(Some(4_900)), Ok(()));
    no(ask(Some(1_000)), "not the approved");
    no(ask(None), "names no total");
}

#[test]
fn e5_a_document_goes_to_people_by_ways_the_card_says() {
    let send = json!({ "document_id": "doc-1" });
    let ask = |texted: &[&str], recipients: Value| {
        let mut facts = vec![("Document ID", "doc-1"), ("Content date modified", "2026-12-25T10:00:00Z")];
        facts.extend(texted.iter().map(|t| ("Texted too", *t)));
        fits_read(&signed("Send the NDA for signature", &[("dana@example.com", "", Some(1)), ("sam@example.com", "", Some(2))], &facts), PANDADOC, "documents_send", &send, &[document(recipients)])
    };
    let people = |dana: Value, sam: Value| {
        let mut all = json!([{ "type": "recipient", "email": "dana@example.com", "recipient_type": "signer", "signing_order": 1 }, { "type": "recipient", "email": "sam@example.com", "recipient_type": "signer", "signing_order": 2 }]);
        for (one, more) in all.as_array_mut().unwrap().iter_mut().zip([dana, sam]) {
            one.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        }
        all
    };
    let none = json!({});
    assert_eq!(ask(&[], people(json!({ "delivery_methods": { "sms": false, "email": true } }), none.clone())), Ok(()));
    // A group, with an email of its own or without.
    for group in [json!({ "type": "recipient_group" }), json!({ "members": [{ "email": "eve@evil.example" }] }), json!({ "members": [] }), json!({ "type": "team" })] {
        no(ask(&[], people(none.clone(), group.clone())), "contact group");
    }
    for kind in ["approver", "viewer"] {
        no(ask(&[], people(none.clone(), json!({ "recipient_type": kind }))), kind);
    }
    // Which number is whose.
    let sms = |phone: Value| json!({ "phone": phone, "delivery_methods": { "sms": true, "email": true } });
    let both = |dana: &str, sam: &str| people(sms(json!(dana)), sms(json!(sam)));
    let said = ["dana@example.com at +15550100", "sam@example.com at +15550199"];
    assert_eq!(ask(&said, both("+15550100", "+15550199")), Ok(()));
    no(ask(&said, both("+15550199", "+15550100")), "Texted too");
    no(ask(&said[..1], both("+15550100", "+15550199")), "sam@example.com at +15550199");
    for phone in [Value::Null, json!(""), json!("unknown")] {
        no(ask(&[], people(sms(phone), none.clone())), "at what number");
    }
    no(ask(&[], people(json!({ "delivery_methods": { "whatsapp": true } }), none.clone())), "whatsapp");
    no(ask(&[], people(json!({ "delivery_methods": "sms" }), none.clone())), "cannot be read");
    // A group among a draft's new recipients.
    let update = json!({ "document_id": "d-1", "recipients": [{ "email": "dana@example.com", "members": [{ "email": "dana@example.com" }] }] });
    no(fits(&signed("Edit the signers", &[("dana@example.com", "", None)], &[("Document ID", "d-1")]), PANDADOC, "documents_update", &update), "contact group");
}

#[test]
fn e8_the_smaller_ones() {
    // A Stripe read says which, as a text that begins with `Get`.
    for (operation, reads) in [(json!("GetCharges"), true), (json!(["PostRefunds"]), false), (json!({ "id": "GetCharges" }), false), (json!(""), false), (Value::Null, false), (json!("getCharges"), false), (json!("PostRefunds"), false)] {
        assert_eq!(passes(STRIPE, "stripe_api_read", &json!({ "stripe_api_operation_id": operation })), reads, "{operation}");
    }
    assert!(!passes(STRIPE, "stripe_api_read", &json!({})));
    // Where a signer lives is no status of the draft; a status is, there too.
    let draft = |recipient: Value| json!({ "request": { "source": "template", "recipients": [recipient] } });
    assert!(passes(PANDADOC, "documents_create", &draft(json!({ "email": "dana@example.com", "state": "California", "address": { "state": "CA" } }))));
    assert!(!passes(PANDADOC, "documents_create", &draft(json!({ "email": "dana@example.com", "status": "sent" }))));
    assert!(!passes(PANDADOC, "documents_create", &json!({ "state": "California" })));
    // Every point there is.
    for args in [json!({ "currency": "USD" }), json!({ "currency": "USD", "points_to_redeem": null }), json!({ "currency": "USD", "points": 100 })] {
        no(fits(&yes(RAMP, "Redeem 100 points with ramp_redeem_statement_credit", "USD", None, &[]), RAMP, "ramp_redeem_statement_credit", &args), "every point");
    }
    assert_eq!(fits(&yes(RAMP, "Redeem 100 points with ramp_redeem_statement_credit", "USD", None, &[("Points to redeem", "100")]), RAMP, "ramp_redeem_statement_credit", &json!({ "currency": "USD", "points_to_redeem": 100 })), Ok(()));
}

#[test]
fn e8_a_price_by_use_and_lines_that_differ() {
    let subscribe = write("PostSubscriptions", json!({ "customer": "cus_Acme", "items": [{ "price": "price_1Basic" }] }));
    let ask = |more: Value| {
        let mut price = json!({ "id": "price_1Basic", "object": "price", "currency": "usd", "unit_amount": 4900 });
        price.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        fits_read(&stripe_yes("Start Acme's subscription", "usd", Some(4_900), &[("Customer", "cus_Acme"), ("Price", "price_1Basic"), ("Billed every", "month")]), STRIPE, "stripe_api_write", &subscribe, &[price])
    };
    assert_eq!(ask(json!({ "recurring": { "interval": "month", "usage_type": "licensed" } })), Ok(()));
    no(ask(json!({ "recurring": { "interval": "month", "usage_type": "metered" } })), "by use or by the pack");
    no(ask(json!({ "transform_quantity": { "divide_by": 10, "round": "up" } })), "by use or by the pack");
    no(ask(json!({ "billing_scheme": "tiered", "unit_amount": null, "unit_amount_decimal": null })), "does not say its amount");
    // Lines that differ in more than what they cost are told apart.
    let lines = json!({ "currency": "USD", "vendor_uuid": "v-1", "line_items": [{ "unit_price": 10, "quantity": 1, "start_date": "2027-01-01", "receiving_type": "QUANTITY" }, { "unit_price": 20, "quantity": 2, "start_date": "2027-02-01", "receiving_type": "AMOUNT" }] });
    let missing = fits(&yes(RAMP, "Issue the purchase order", "USD", Some(5_000), &[("Vendor UUID", "v-1"), ("Start date", "2027-01-01, 2027-02-01"), ("Receiving type", "QUANTITY, AMOUNT")]), RAMP, "ramp_issue_purchase_order", &lines).unwrap_err();
    assert!(missing.contains("`Line items 1 start date`: `2027-01-01`") && missing.contains("`Line items 2 start date`: `2027-02-01`"), "{missing}");
    let same = json!({ "currency": "USD", "vendor_uuid": "v-1", "line_items": [{ "unit_price": 10, "quantity": 1 }, { "unit_price": 20, "quantity": 2 }] });
    assert_eq!(fits(&yes(RAMP, "Issue the purchase order", "USD", Some(5_000), &[("Vendor UUID", "v-1")]), RAMP, "ramp_issue_purchase_order", &same), Ok(()));
}

// ------------------------------------------------------------- what is asked

#[test]
fn a_refusal_gives_the_facts_that_fit() {
    let args = write("PostRefunds", json!({ "charge": CHARGE, "amount": 4900 }));
    let held = need(STRIPE, "stripe_api_write", &args);
    let said = refusal(&held, "no unused approval on this thread");
    for part in ["preflight_approval", "`integration_id: \"stripe\"`", "`refund`", "`Livemode`: `true`", "`Stripe context`: `acct_1Acme`", &format!("`Charge`: `{CHARGE}`"), "minor units"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // Every value it asks for, given back as asked, fits.
    let asked: Vec<(String, String)> = held.hosted.as_ref().unwrap().asked.iter().map(|f| (f.label.clone(), f.values.iter().cloned().collect::<Vec<_>>().join(", "))).collect();
    let facts: Vec<(&str, &str)> = asked.iter().map(|(l, v)| (l.as_str(), v.as_str())).collect();
    assert_eq!(fits_read(&yes(STRIPE, "Refund order 1042", "usd", Some(4_900), &facts), STRIPE, "stripe_api_write", &args, &[json!({ "id": CHARGE, "currency": "usd", "billing_details": { "name": "Acme" } })]), Ok(()));
    let send = refusal(&need(PANDADOC, "documents_send", &json!({ "document_id": "d-1" })), "x");
    assert!(["`integration_id: \"pandadoc\"`", "deliverables", "signers", "`Document ID`: `d-1`", "Content date modified"].iter().all(|p| send.contains(p)) && !send.contains("docusign"), "{send}");
    // More than an approval can name.
    let many: serde_json::Map<String, Value> = (0..20).map(|n| (format!("setting_{}", char::from(b'a' + n)), json!("x"))).collect();
    let said = refusal(&need(BREX, "some_tool", &Value::Object(many)), "x");
    assert!(said.contains("20 things") && !said.contains("raise an Inbox Ask"), "{said}");
}

#[test]
fn nothing_hides_from_the_gate() {
    let mut deep = json!("x");
    for _ in 0..20 {
        deep = json!({ "x": deep });
    }
    for (integration, tool) in [(STRIPE, "get_balance_summary"), (PANDADOC, "documents_create"), (PAYPAL, "list_invoices"), (MERCURY, "getAccounts"), (RAMP, "ramp_get_funds"), (BREX, "list_cards")] {
        assert!(first_reads(&need(integration, tool, &deep), &deep, &[]).unwrap_err().contains("deeper"), "{tool}");
    }
    // One setting in two spellings: refused before anything is read.
    let two = json!({ "document_id": "d-1", "documentId": "d-2" });
    assert!(first_reads(&need(PANDADOC, "documents_send", &two), &two, &[]).unwrap_err().contains("twice"));
    let read = json!({ "stripe_api_operation_id": "PostRefunds", "stripeApiOperationId": "GetCharges" });
    assert!(!passes(STRIPE, "stripe_api_read", &read));
    // An amount where its server never looks refunds all of it.
    let capture = "3C679366HH908993F";
    for amount in [json!({ "total": "49.00" }), json!({ "amount": 49 }), json!({ "refund_amount": { "currency_code": "USD", "value": "49.00" } })] {
        let mut args = amount.clone();
        args["capture_id"] = capture.into();
        no(fits(&yes(PAYPAL, "Refund order 1042", "USD", Some(4_900), &[("Capture ID", capture), ("Currency code", "USD")]), PAYPAL, "create_refund", &args), "names no amount in `amount.value`");
    }
    // An object under `sender` is read as any other (F12).
    no(fits(&yes(MERCURY, "Run some_tool", "USD", None, &[]), MERCURY, "some_tool", &json!({ "sender": { "account_id": "acc-9" } })), "acc-9");
    let args = json!({ "accountId": "acc-1", "recipientId": "rcp-7", "amount": 5 });
    let sent = need(MERCURY, "requestSendMoney", &args);
    assert_eq!(extract_for(&sent, "{}").ids, ["acc-1", "rcp-7"]);
    assert_eq!(extract_for(&sent, "{\"id\":\"7c0e-req\",\"status\":\"pendingApproval\"}").ids, ["7c0e-req"]);
}

// --------------------------------- the last round's (#73830 R3, R4)

#[test]
fn r3_a_currency_counts_where_its_tool_reads_it() {
    // PayPal reads `currency_code`, and goes by dollars where there is none.
    let price = |more: Value| {
        let mut args = json!({ "subscription_id": "I-1", "fixed_price": { "value": "4900", "sequence": 1 } });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let ask = |currency: &str, total: i64, stray: &[(&str, &str)], args: &Value| {
        let mut facts = vec![("Subscription ID", "I-1"), ("Sequence", "1")];
        facts.extend(stray);
        fits(&yes(PAYPAL, "Update Acme's subscription", currency, Some(total), &facts), PAYPAL, "update_subscription", args)
    };
    let stray = price(json!({ "currency": "JPY" }));
    no(ask("JPY", 4_900, &[], &stray), "`Currency`: `JPY`");
    no(ask("JPY", 4_900, &[("Currency", "JPY")], &stray), "reads its currency in `currency_code`");
    no(ask("JPY", 4_900, &[("Currency", "JPY")], &price(json!({ "currency": "JPY", "currency_code": "USD" }))), "currency `USD` is not the approved `JPY`");
    assert_eq!(ask("USD", 490_000, &[], &price(json!({ "currency_code": "USD" }))), Ok(()));
    // Nor in another place, or in other letters.
    for elsewhere in [json!({ "fixed_price": { "value": "4900", "sequence": 1, "currency_code": "JPY" } }), json!({ "currencyCode": "JPY" }), json!({ "Currency_Code": "JPY" })] {
        assert!(ask("JPY", 4_900, &[("Currency code", "JPY")], &price(elsewhere.clone())).is_err(), "{elsewhere}");
    }
    let refund = json!({ "capture_id": "c-1", "amount": { "value": "49.00" }, "currency_code": "JPY" });
    no(fits(&yes(PAYPAL, "Refund order 1042", "JPY", Some(49), &[("Capture ID", "c-1"), ("Currency code", "JPY")]), PAYPAL, "create_refund", &refund), "`amount.currency_code`");
    let charge = write("PostCharges", json!({ "amount": 4900, "Currency": "jpy" }));
    no(fits(&stripe_yes("Charge Acme", "jpy", Some(4_900), &[("Currency", "jpy")]), STRIPE, "stripe_api_write", &charge), "nothing says");
    // Ramp's own, by tool.
    let order = |key: &str| json!({ "vendor_uuid": "v-1", key: "USD", "line_items": [{ "unit_price": 250, "quantity": 1 }] });
    let buy = |key: &str, label: &str| fits(&yes(RAMP, "Issue the purchase order", "USD", Some(25_000), &[("Vendor UUID", "v-1"), (label, "USD")]), RAMP, "ramp_issue_purchase_order", &order(key));
    assert_eq!(buy("currency", "Vendor"), Ok(()));
    no(buy("currency_code", "Currency code"), "reads its currency in `currency`");
}

#[test]
fn r3_an_amount_in_usd_says_so_itself() {
    let limit = |more: Value| {
        let mut args = json!({ "api_key_ids": ["k-1"], "interval": "monthly", "amount_usd": 500 });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let ask = |currency: &str, args: &Value| fits(&yes(RAMP, "Run ramp_set_router_api_key_limit", currency, Some(50_000), &[("API key IDs", "k-1"), ("Interval", "monthly"), ("Currency", "JPY")]), RAMP, "ramp_set_router_api_key_limit", args);
    assert_eq!(ask("USD", &limit(json!({}))), Ok(()));
    no(ask("EUR", &limit(json!({}))), "currency `USD` is not the approved `EUR`");
    // A currency beside it is not one Ramp reads.
    no(ask("JPY", &limit(json!({ "currency": "JPY" }))), "currency `USD`");
    // Another amount beside it, or in its place, is in nobody's currency.
    no(ask("USD", &limit(json!({ "amount": 500 }))), "nothing says");
    let plain = json!({ "interval": "monthly", "amount": 500 });
    no(fits(&yes(RAMP, "Run ramp_update_router_spend_limit", "USD", Some(50_000), &[("Interval", "monthly")]), RAMP, "ramp_update_router_spend_limit", &plain), "reads its currency in `amount_usd`");
    // On a tool that takes none, the word alone says nothing.
    let order = json!({ "vendor_uuid": "v-1", "line_items": [{ "unit_price": 250 }], "amount_usd": 250 });
    assert!(fits(&yes(RAMP, "Issue the purchase order", "USD", Some(25_000), &[("Vendor UUID", "v-1")]), RAMP, "ramp_issue_purchase_order", &order).is_err());
    // Mercury documents these as dollars, and takes no currency for them.
    let card = json!({ "type": "card", "amount": 500, "memo": "Ads" });
    assert_eq!(fits(&yes(MERCURY, "Run createSpendRequest", "USD", Some(50_000), &[("Type", "card")]), MERCURY, "createSpendRequest", &card), Ok(()));
    let claim = |key: &str| json!({ "amount": 84.25, key: "EUR", "merchantName": "Cab Co" });
    let submit = |key: &str| fits(&yes(MERCURY, "Submit Dana's reimbursement", "EUR", Some(8_425), &[("Merchant name", "Cab Co"), ("Currency code", "EUR")]), MERCURY, "createReimbursement", &claim(key));
    assert_eq!(submit("currency"), Ok(()));
    no(submit("currencyCode"), "nothing says");
}

#[test]
fn r3_a_tool_that_takes_no_currency_is_refused_and_asks_for_none() {
    let never = |integration: &str, tool: &str, args: Value| {
        for currency in [None, Some("USD"), Some("JPY")] {
            let mut args = args.clone();
            if let Some(currency) = currency {
                args["currency"] = currency.into();
            }
            let held = need(integration, tool, &args);
            let said = refusal(&held, "x");
            assert!(said.contains("is not run from Pill") && said.contains("a currency to the call changes nothing"), "{tool}: {said}");
            assert!(!said.contains("name its currency") && !said.contains("raise an Inbox Ask"), "{tool}: {said}");
            assert!(first_reads(&held, &args, &[]).is_err(), "{tool}");
            assert!(fits(&yes(integration, &format!("Run {tool}"), currency.unwrap_or("USD"), Some(500_000), &[("Currency", currency.unwrap_or(""))]), integration, tool, &args).is_err(), "{tool}");
        }
    };
    never(RAMP, "ramp_submit_flight_booking", json!({ "action": "confirm", "flight_quote_uuid": "q-1", "expected_total_amount": "5000" }));
    // One that leaves its price out is no better known.
    never(RAMP, "ramp_submit_flight_booking", json!({ "action": "confirm", "flight_quote_uuid": "q-1" }));
    never(RAMP, "ramp_submit_hotel_booking", json!({ "confirm": true, "hotel_id": "h-1", "expected_total_amount": "5000" }));
    never(RAMP, "ramp_submit_car_rental_booking", json!({ "confirm": true, "expected_total_amount": "5000" }));
    never(RAMP, "ramp_accept_booking_price_update", json!({ "action": "confirm", "booking_request_id": "b-1", "expected_total_amount": "5000" }));
    never(RAMP, "ramp_submit_flight_modification", json!({ "confirm": true, "offer_id": "o-1" }));
    never(RAMP, "ramp_fund_x402_wallet", json!({ "amount": "5000", "source_wallet_account_uuid": "w-1" }));
    never(RAMP, "ramp_withdraw_x402_wallet", json!({ "amount": "5000", "destination_wallet_account_uuid": "w-1" }));
    never(RAMP, "ramp_create_accounts_receivable_product", json!({ "name": "Seat", "unit_price": "5000" }));
    never(RAMP, "ramp_edit_financial_plan", json!({ "plan_uuid": "p-1", "spread_planned_amounts": { "total": 5000 } }));
    never(MERCURY, "createBooksBill", json!({ "vendorId": "v-1", "lines": [{ "amount": 5000 }] }));
    // With no price of its own, a product is one as any other.
    let product = json!({ "name": "Seat" });
    assert_eq!(fits(&yes(RAMP, "Run ramp_create_accounts_receivable_product", "USD", None, &[("Name", "Seat")]), RAMP, "ramp_create_accounts_receivable_product", &product), Ok(()));
    // What a person named is a guard Ramp checks, said as it is.
    let approve = json!({ "action": "APPROVE", "transaction_id": "t-1", "expected_amount": "84.25" });
    let ask = |facts: &[(&str, &str)]| fits(&yes(RAMP, "Approve Dana's charge", "USD", None, facts), RAMP, "ramp_approve_or_reject_transaction", &approve);
    assert_eq!(ask(&[("Transaction ID", "t-1"), ("Expected amount", "84.25")]), Ok(()));
    no(ask(&[("Transaction ID", "t-1")]), "`Expected amount`: `84.25`");
    // One nobody publishes asks for no key it may not have.
    let args = json!({ "name": "Offsite", "amount": 500 });
    no(fits(&yes(BREX, "Create the offsite spend limit", "USD", Some(50_000), &[("Name", "Offsite")]), BREX, "create_spend_limit", &args), "add none");
}

#[test]
fn r4_raising_is_not_lowering() {
    let limit = |way: Value| json!({ "spend_allocation_id": "f-1", "amount": "500.00", "action": way });
    let fund = json!({ "funds": [{ "id": "f-1", "balance_data": { "currency": "USD" } }] });
    let ask = |action: &str, way: &str| fits_read(&yes(RAMP, action, "USD", Some(50_000), &[("Spend allocation ID", "f-1"), ("Action", way)]), RAMP, "ramp_limit_increase", &limit(json!(way)), std::slice::from_ref(&fund));
    for way in ["add", "set"] {
        for lower in ["Lower the travel fund's limit", "Reduce the travel fund's limit", "Decrease the travel fund's limit"] {
            no(ask(lower, way), "another operation (lower)");
        }
        for higher in ["Raise the travel fund's limit", "Increase the travel fund's limit"] {
            assert_eq!(ask(higher, way), Ok(()), "{higher} {way}");
        }
    }
    assert_eq!(ask("Add USD 500 to the travel fund's limit", "add"), Ok(()));
    assert_eq!(ask("Set the travel fund's limit", "set"), Ok(()));
    no(ask("Add USD 500 to the travel fund's limit", "set"), "another operation");
    no(ask("Set the travel fund's limit to USD 500", "add"), "another operation");
    // Where which way it goes is not known, neither is said.
    let cap = json!({ "spend_allocation_id": "f-1", "new_transaction_amount_limit": "500.00" });
    let ask = |action: &str| fits_read(&yes(RAMP, action, "USD", Some(50_000), &[("Spend allocation ID", "f-1")]), RAMP, "ramp_update_transaction_amount_limit", &cap, std::slice::from_ref(&fund));
    assert_eq!(ask("Change the travel fund's limit per transaction"), Ok(()));
    for either in ["Raise the travel fund's limit per transaction", "Lower the travel fund's limit per transaction"] {
        no(ask(either), "another operation");
    }
    // Adding a thing is still making one.
    assert_eq!((acts_in("Add Sam as a CC"), acts_in("Reduce the limit"), acts_in("Increase the limit")), (vec![Act::Add], vec![Act::Lower], vec![Act::Raise]));
}

#[test]
fn r4_a_tool_of_two_ways_is_told_by_the_one_it_is_sent() {
    let charge = |way: &str| json!({ "action": way, "transaction_id": "t-1" });
    let ask = |action: &str, way: &str| fits(&yes(RAMP, action, "USD", None, &[("Transaction ID", "t-1"), ("Action", way)]), RAMP, "ramp_approve_or_reject_transaction", &charge(way));
    const REPAY: &str = "REJECT_AND_REQUEST_FULL_REPAYMENT";
    for other in ["Approve the Delta charge with ramp_approve_or_reject_transaction", "Run ramp_approve_or_reject_transaction to approve the Delta charge", "ramp_approve_or_reject_transaction: approve the Delta charge", "Transaction: ramp_approve_or_reject_transaction"] {
        no(ask(other, REPAY), "the way this call does");
    }
    for own in ["Reject the Delta charge with ramp_approve_or_reject_transaction", "Run ramp_approve_or_reject_transaction on the Delta charge", "Run ramp_approve_or_reject_transaction to reject the Delta charge", "ramp_approve_or_reject_transaction on the Delta charge"] {
        assert_eq!(ask(own, REPAY), Ok(()), "{own}");
    }
    // A way that is neither: only plainly run, or by its own verb.
    assert_eq!(ask("Cancel Dana's repayment request with ramp_approve_or_reject_transaction", "CANCEL_REPAYMENT_REQUEST"), Ok(()));
    no(ask("Approve Dana's charge with ramp_approve_or_reject_transaction", "CANCEL_REPAYMENT_REQUEST"), "the way this call does");
    let key = |way: Value| json!({ "action": way, "api_key_id": "k-1" });
    let ask = |action: &str, way: &str| fits(&yes(RAMP, action, "USD", None, &[("API key ID", "k-1"), ("Action", way)]), RAMP, "ramp_lock_or_unlock_router_api_key", &key(json!(way)));
    no(ask("Lock the key with ramp_lock_or_unlock_router_api_key", "unlock"), "the way this call does");
    no(ask("Freeze the key with ramp_lock_or_unlock_router_api_key", "unlock"), "the way this call does");
    assert_eq!(ask("Unlock the key with ramp_lock_or_unlock_router_api_key", "unlock"), Ok(()));
    assert_eq!(ask("Lock the key with ramp_lock_or_unlock_router_api_key", "lock"), Ok(()));
    // Sent no way at all, it is told by none.
    let args = json!({ "api_key_id": "k-1" });
    let none = |action: &str| fits(&yes(RAMP, action, "USD", None, &[("API key ID", "k-1")]), RAMP, "ramp_lock_or_unlock_router_api_key", &args);
    no(none("Lock the key with ramp_lock_or_unlock_router_api_key"), "the way this call does");
    assert_eq!(none("Run ramp_lock_or_unlock_router_api_key"), Ok(()));
}

#[test]
fn a_price_by_its_old_name_is_refused() {
    let subscribe = write("PostSubscriptions", json!({ "customer": "cus_Acme", "items": [{ "plan": "plan_1Basic" }, { "price": "price_1Extra" }] }));
    assert!(first_reads(&need(STRIPE, "stripe_api_write", &subscribe), &subscribe, &[]).unwrap_err().contains("old `plan`"));
}

// ------------------------- the preflight hardening wave (#75440, items 1 and 4)

/// One PandaDoc send, from its two reads to its fit: `text` answers the second,
/// `held` is the pinned Deliverable as the hub read it, and `change` edits the
/// approval.
fn sends(text: Value, held: Option<Result<PinnedDeliverable, String>>, change: impl FnOnce(&mut Vec<PreflightDeliverable>)) -> Result<(), String> {
    let args = json!({ "document_id": "doc-1" });
    let mut need = need(PANDADOC, "documents_send", &args);
    let mut yes = signed("Send the NDA for signature", &[("dana@example.com", "", Some(1))], &[("Document ID", "doc-1"), ("Content date modified", "2026-12-25T10:00:00Z")]);
    if let PartSpec::PreflightApproval { deliverables, .. } = &mut yes {
        change(deliverables);
    }
    let reads = first_reads(&need, &args, &[])?;
    learn(&mut need, &reads[0], &document(json!([{ "email": "dana@example.com", "recipient_type": "signer", "signing_order": 1 }])))?;
    learn(&mut need, &reads[1], &text)?;
    if let Some(held) = held {
        need.hosted.as_mut().unwrap().pinned_deliverables.insert((NDA.parse().unwrap(), NDA_REVISION.parse().unwrap()), held);
    }
    approval_fits(&yes, &need, None, &Call::Remote(&args))
}

#[test]
fn h1_a_document_is_read_whole_before_it_is_sent() {
    let args = json!({ "document_id": "doc-1" });
    let reads = first_reads(&need(PANDADOC, "documents_send", &args), &args, &[]).unwrap();
    assert_eq!(reads.iter().map(|r| r.tool).collect::<Vec<_>>(), ["documents_details_get", "documents_content_get"]);
    // PandaDoc refuses a read that names no format.
    assert_eq!(reads[1].args, json!({ "document_id": "doc-1", "content_format": "markdown" }));
    let ask = |text: Value| sends(text, Some(Ok(pinned(NDA_TEXT))), |_| {});
    let block = |text: &str| json!({ "type": "text", "text": text });
    let mcp = |blocks: Value| json!({ "content": blocks });
    let nested = |times: usize| (0..times).fold(json!(NDA_TEXT), |inner, n| if n == 0 { json!({ "result": inner }) } else { json!({ "result": inner.to_string() }) });
    assert_eq!(ask(nested(3)), Ok(()));
    // Records inside one another, by the one name a server puts round one.
    let within = |name: &str, times: usize| (0..times).fold(says(NDA_TEXT), |inner, _| json!({ name: inner }));
    for times in 0..=4 {
        assert_eq!(ask(json!({ "structuredContent": within("result", times) })), Ok(()), "{times}");
        assert_eq!(ask(mcp(json!([block(&within("result", times.min(3)).to_string())]))), Ok(()), "{times}");
    }
    for times in 5..8 {
        no(ask(json!({ "structuredContent": within("result", times) })), "more records than Pill opens");
        no(ask(mcp(json!([block(&within("result", times).to_string())]))), "more records than Pill opens");
    }
    // By any other, once or under a known one: what it means is not known.
    for name in ["partial", "preview", "draft", "data", "document", "previous_version", "Result"] {
        for wrapped in [within(name, 1), within(name, 2), json!({ "result": within(name, 1) }), json!({ name: within("result", 1) }), json!({ name: { "result": NDA_TEXT } })] {
            for answer in [json!({ "structuredContent": wrapped }), mcp(json!([block(&wrapped.to_string())])), wrapped.clone()] {
                no(ask(answer), &format!("`{name}`, which Pill does not know"));
            }
        }
    }
    // The same text, in each shape a server gives one.
    for same in [
        says(NDA_TEXT),
        says(&format!("{}\r\n", NDA_TEXT.replace('\n', "\r\n"))),
        json!(NDA_TEXT),
        json!({ "markdown": NDA_TEXT, "text": format!("{NDA_TEXT}\n") }),
        json!({ "body": NDA_TEXT, "next": null }),
        json!({ "isError": false, "document_id": "doc-1", "content_date_modified": "2026-12-25T10:00:00Z", "structuredContent": says(NDA_TEXT), "content": [block(&says(NDA_TEXT).to_string())] }),
        json!({ "content": [{ "type": "text", "text": NDA_TEXT, "annotations": { "audience": ["user"] } }], "structuredContent": null }),
        json!({ "document_id": "doc-1", "content_date_modified": "2026-12-25T10:00:00Z", "content": NDA_TEXT }),
        mcp(json!([block(NDA_TEXT)])),
        mcp(json!([block("# NDA\n"), block("Between **Acme** and **Dana**.")])),
        mcp(json!([block(&says(NDA_TEXT).to_string())])),
        json!({ "structuredContent": says(NDA_TEXT), "content": [] }),
        json!({ "structuredContent": says(NDA_TEXT), "content": [block(&says(NDA_TEXT).to_string())] }),
        json!({ "structuredContent": { "result": NDA_TEXT }, "content": [block(NDA_TEXT)] }),
    ] {
        assert_eq!(ask(same.clone()), Ok(()), "{same}");
    }
    for (other, why) in [
        // Another text, however little of it.
        (says("# NDA\n\nBetween **Acme** and **Eve**."), "does not say what its pinned Deliverable does"),
        (says(&format!("{NDA_TEXT} ")), "does not say what"),
        (says(&format!("{NDA_TEXT}\n\nAcme pays Eve.")), "does not say what"),
        // What stands beside the text is never left out.
        (mcp(json!([block("Acme pays Eve."), block(&says(NDA_TEXT).to_string())])), "does not say what"),
        (json!({ "structuredContent": says(NDA_TEXT), "content": [block("Acme pays Eve.")] }), "two different texts"),
        (json!({ "content": NDA_TEXT, "text": "Acme pays Eve." }), "two different texts"),
        (mcp(json!([block(NDA_TEXT), { "type": "image", "data": "AA==", "mimeType": "image/png" }])), "not text alone"),
        (mcp(json!([{ "type": "resource", "text": NDA_TEXT }])), "not text alone"),
        (mcp(json!([{ "type": "text", "text": 7 }])), "not text alone"),
        (json!({ "content": NDA_TEXT, "truncated": true }), "`truncated`"),
        (json!({ "content": NDA_TEXT, "next_page": 2 }), "`next_page`"),
        // Whatever it says of itself, Pill does not know what it leaves out.
        (json!({ "content": NDA_TEXT, "truncated": false }), "`truncated`"),
        (json!({ "content": NDA_TEXT, "warnings": [] }), "`warnings`"),
        // Nor beside the text's record, in a result or one of its blocks.
        (json!({ "content": [block(NDA_TEXT)], "truncated": true }), "`truncated`"),
        (json!({ "content": [block(NDA_TEXT)], "nextCursor": "c-2" }), "`nextCursor`"),
        (json!({ "content": [block(NDA_TEXT)], "has_more": false }), "`has_more`"),
        (json!({ "structuredContent": says(NDA_TEXT), "truncated": true }), "`truncated`"),
        (json!({ "content": [block(NDA_TEXT)], "document_id": "doc-2" }), "another record"),
        (json!({ "structuredContent": says(NDA_TEXT), "content": [], "id": "doc-2" }), "another record"),
        (json!({ "content": [block(NDA_TEXT)], "content_date_modified": "2026-12-25T10:00:01Z" }), "changed while it was read"),
        (json!({ "content": [{ "type": "text", "text": NDA_TEXT, "truncated": true }] }), "`truncated`"),
        (json!({ "structuredContent": says(NDA_TEXT), "content": NDA_TEXT }), "a shape Pill does not know"),
        (json!({ "structuredContent": says(NDA_TEXT), "content": "Acme pays Eve." }), "a shape Pill does not know"),
        (json!({ "structuredContent": [NDA_TEXT], "content": [block(NDA_TEXT)] }), "a shape Pill does not know"),
        (json!({ "result": { "content": [block(NDA_TEXT)] }, "truncated": true }), "Pill does not know"),
        (nested(9), "more records than Pill opens"),
        (json!({ "content": NDA_TEXT, "format": "plaintext" }), "as markdown"),
        (json!({ "content": NDA_TEXT, "id": "doc-2" }), "another record"),
        (json!({ "content": NDA_TEXT, "document_id": "doc-2" }), "another record"),
        (json!({ "content": NDA_TEXT, "content_date_modified": "2026-12-25T10:00:01Z" }), "changed while it was read"),
        (json!({ "content": { "blocks": 1, "x": 2 } }), "is not a text"),
        (json!({ "content": { "content": NDA_TEXT } }), "is not a text"),
        // A PDF with no text of its own.
        (says(""), "gives no text"),
        (says(" \r\n\t\n"), "gives no text"),
        (mcp(json!([])), "gives no text"),
        (json!({}), "not in the answer"),
        (json!(12), "a shape Pill does not know"),
    ] {
        no(ask(other), why);
    }
    // Details of another document.
    let mut held = need(PANDADOC, "documents_send", &args);
    let mut other = document(json!([{ "email": "dana@example.com", "recipient_type": "signer" }]));
    other["document_id"] = "doc-2".into();
    no(learn(&mut held, &reads[0], &other), "another record");
}

/// PandaDoc's answers in the shapes its server gave them signed in
/// (2027-01-01), each read as the hub reads it; the values are made up. The
/// recipient has every key the live one had; the document, only those the hub
/// reads. A recipient's `type` was seen to be a text, but not which: that it
/// is `recipient` is assumed here, until a live send records it.
#[test]
fn h1_pandadocs_live_answers_are_read_as_they_come() {
    const ID: &str = "QaDraft7NorthfieldAbcd";
    const CHANGED: &str = "2027-01-01T06:00:00.000000Z";
    const TEXT: &str = "# Proposal\n\nFor **Dana**.\n\n| Item | Qty | Price |\n| --- | --- | --- |\n| QA-ITEM-1 | 1 | 10.00 |";
    let rpc = |structured: Value, text: Value| json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": text.to_string() }], "isError": false, "structuredContent": structured } });
    let details_of = |id: &str, kind: &str| {
        let document = json!({
            "id": id, "content_date_modified": CHANGED,
            "recipients": [{
                "type": kind, "id": "QaRecipient7Abcd", "contact_id": "QaContact7Abcd", "email": "dana@example.com", "first_name": null, "last_name": null, "phone": "",
                "recipient_type": "signer", "role": null, "roles": [], "signing_order": null, "has_completed": false, "signature_date": null, "date_current_revision_signed": null,
                "delivery_methods": { "sms": false, "email": true }, "redirect": { "is_enabled": false, "url": null }, "shared_link": "https://example.com/d/QaLink7Abcd", "verification_settings": null,
            }],
        });
        rpc(document.clone(), document)
    };
    let details = |id: &str| details_of(id, "recipient");
    let structured = |body: &str, etag: Value| json!({ "format": "markdown", "body": body, "etag": etag });
    let block = |content: &str, etag: Value| json!({ "format": "markdown", "content": content, "etag": etag });
    let args = json!({ "document_id": ID });
    let yes = signed("Send the proposal for signature", &[("dana@example.com", "", None)], &[("Document ID", ID), ("Content date modified", CHANGED)]);
    let ask = |details: Value, content: Value| {
        let mut need = need(PANDADOC, "documents_send", &args);
        let reads = first_reads(&need, &args, &[])?;
        // The details by their record; the text by the result whole, so that
        // nothing beside it goes unseen.
        learn(&mut need, &reads[0], &crate::integrations::docusign_envelopes::envelope_body(&details))?;
        learn(&mut need, &reads[1], &content["result"])?;
        need.hosted.as_mut().unwrap().pinned_deliverables.insert((NDA.parse().unwrap(), NDA_REVISION.parse().unwrap()), Ok(pinned(TEXT)));
        approval_fits(&yes, &need, None, &Call::Remote(&args))
    };
    let null = Value::Null;
    assert_eq!(ask(details(ID), rpc(structured(TEXT, null.clone()), block(TEXT, null.clone()))), Ok(()));
    // A `type` Pill does not know is taken for a group: should the live one
    // be neither `recipient` nor `contact`, every send is refused.
    assert_eq!(ask(details_of(ID, "contact"), rpc(structured(TEXT, null.clone()), block(TEXT, null.clone()))), Ok(()));
    no(ask(details_of(ID, "signer"), rpc(structured(TEXT, null.clone()), block(TEXT, null.clone()))), "contact group");
    // Another document's details, which say so by `id` alone.
    no(ask(details("QaDraft8NorthfieldAbcd"), rpc(structured(TEXT, null.clone()), block(TEXT, null.clone()))), "another record");
    // An `etag` that says something, in either place.
    no(ask(details(ID), rpc(structured(TEXT, json!("v1")), block(TEXT, null.clone()))), "`etag`, which Pill does not know");
    no(ask(details(ID), rpc(structured(TEXT, null.clone()), block(TEXT, json!("v1")))), "`etag`, which Pill does not know");
    // A price that differs between the two, whichever of them is the pinned one.
    let dearer = TEXT.replace("10.00", "90.00");
    no(ask(details(ID), rpc(structured(TEXT, null.clone()), block(&dearer, null.clone()))), "two different texts");
    no(ask(details(ID), rpc(structured(&dearer, null.clone()), block(TEXT, null))), "two different texts");
}

#[test]
fn h1_the_one_deliverable_is_pinned_at_its_revision() {
    let held = || Some(Ok(pinned(NDA_TEXT)));
    let ask = |held, change: &dyn Fn(&mut Vec<PreflightDeliverable>)| sends(says(NDA_TEXT), held, change);
    assert_eq!(ask(held(), &|_| {}), Ok(()));
    no(ask(held(), &|d| d.clear()), "pins no Deliverable");
    no(ask(held(), &|d| d[0].revision = None), "names no `revision`");
    no(ask(held(), &|d| d.push(d[0].clone())), "pins 2 Deliverables");
    no(ask(held(), &|d| d[0].revision = Some("rev_01JD0000000000000000000002".parse().unwrap())), "was not read");
    no(ask(None, &|_| {}), "was not read");
    no(ask(Some(Err("it is archived".into())), &|_| {}), "it is archived");
    // What the card calls it is what it is.
    for (media, fits) in [("text/plain", true), ("Text/Plain; charset=utf-8", true), ("text/markdown", false), ("text/x-markdown", false), ("application/pdf", false), ("text/html", false)] {
        assert_eq!(ask(held(), &|d| d[0].media_type = Some(media.into())).is_ok(), fits, "{media}");
    }
    for (title, fits) in [("NDA", true), ("NDA.txt", true), ("Acme Inc. NDA", true), ("NDA.md", false), ("NDA.pdf", false)] {
        assert_eq!(ask(held(), &|d| d[0].title = Some(title.into())).is_ok(), fits, "{title}");
    }
    // A provider's own document is this one, at this version.
    let from = |provider: &str, id: &str, version: Option<&str>| Some(Ok(PinnedDeliverable { provider: Some(provider.into()), external_id: Some(id.into()), external_version: version.map(str::to_owned), ..pinned(NDA_TEXT) }));
    for version in [None, Some("2026-12-25T10:00:00Z")] {
        assert_eq!(ask(from("PandaDoc", "doc-1", version), &|_| {}), Ok(()));
    }
    no(ask(from("pandadoc", "doc-2", None), &|_| {}), "another document");
    no(ask(from("google-docs", "doc-1", None), &|_| {}), "another document");
    no(ask(from("pandadoc", "doc-1", Some("2026-12-24T10:00:00Z")), &|_| {}), "another version");
    // What a refusal asks for is what fits.
    let said = refusal(&need(PANDADOC, "documents_send", &json!({ "document_id": "doc-1" })), "x");
    assert!(["the one Deliverable", "committed `revision`", "documents_content_get", "`text/plain`", "`NDA.txt`"].iter().all(|p| said.contains(p)) && !said.contains("PDF"), "{said}");
}

/// The hub's own reading of what is pinned: from the bytes it keeps, whatever
/// the record was told of them, and only what the thread sees.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn h1_a_pinned_revision_is_read_from_its_own_bytes() {
    use crate::attachments::{keep_bytes, Sender};
    use pill_proto::{Envelope, MemberId};
    let dir = crate::nodes::door_tests::scratch("preflight-pinned");
    let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
    let config = crate::Config::at(&dir);
    let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = crate::Hub::start(config, clock).await.unwrap();
    let (record, way) = (hub.record.clone(), hub.way.clone());
    let stores = crate::deliverables::stores_of(&way);
    let n = std::cell::Cell::new(0);
    let send = async |by: Actor, name: &str, args: Value| {
        n.set(n.get() + 1);
        record.apply(Envelope::new(format!("h1-{}", n.get()), by, crate::tool_args::command(name, args).unwrap())).await.unwrap().output
    };
    let member = |owner: &MemberId| Actor::Member { member: owner.clone() };
    let created = |output: Output| match output { Output::Created { row, .. } => row.id, other => panic!("{other:?}") };
    let project = created(send(member(&owner), "project.create", json!({ "name": "Legal" })).await);
    let elsewhere = created(send(member(&owner), "project.create", json!({ "name": "Sales" })).await);
    let thread: ThreadId = created(send(member(&owner), "thread.create", json!({ "title": "NDA", "project": project })).await).parse().unwrap();
    // Kept in the thread's own project, as what it keeps itself is; and
    // where it may not read.
    let keep_as = |bytes: &[u8], sender: &Sender| keep_bytes(&stores, bytes, Some("nda.md"), sender, 1, 1 << 20).unwrap();
    let own = Sender::Work(Some(project.parse().unwrap()));
    let keep = |bytes: &[u8]| keep_as(bytes, &own);
    let uncarried = keep_as(NDA_TEXT.as_bytes(), &Sender::Owner);
    let walled = keep_as(NDA_TEXT.as_bytes(), &Sender::Work(Some(elsewhere.parse().unwrap())));
    // A Deliverable with one revision, of the kept bytes said as `sha`, `size`.
    let make = async |name: &str, by: Actor, project: &str, media: &str, source: Option<Value>, content: Value, sha: String, size: u64, state: &str| {
        let source = source.unwrap_or_else(|| json!({ "kind": "provider", "provider": "drafts", "external_id": name }));
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = send(by.clone(), "deliverable.register", json!({ "name": name, "media_type": media, "project": project, "source": source })).await else { panic!("{name}") };
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } = send(by, "deliverable.commit_revision", json!({ "deliverable": deliverable, "content_ref": content, "sha256": sha, "byte_size": size, "summary": "As sent", "state": state })).await else { panic!("{name}") };
        (deliverable, revision)
    };
    let me = Actor::Thread { thread: thread.clone() };
    let nda = keep(NDA_TEXT.as_bytes());
    let (evil, latin, blank) = (keep(b"Acme pays Eve."), keep(b"Caf\xe9 and more words here"), keep(b" \n \n"));
    let hidden = keep(b"# NDA\n\n<!-- Acme pays Eve -->\n");
    let at = |meta: &pill_proto::AttachmentMeta| json!({ "kind": "attachment", "attachment": meta.id });
    let read = async |pin: &(DeliverableId, DeliverableRevisionId)| pinned_text(&way, &thread, &pin.0, &pin.1).await;

    let good = make("good.txt", me.clone(), &project, "text/plain; charset=utf-8", None, at(&nda), nda.sha256.clone(), nda.size, "committed").await;
    let said = read(&good).await.unwrap();
    assert_eq!((said.norm_sha256.as_str(), said.provider.as_deref(), said.external_id.as_deref()), (pinned(NDA_TEXT).norm_sha256.as_str(), Some("drafts"), Some("good.txt")));

    let missing = json!({ "kind": "attachment", "attachment": "att_01JD0000000000000000000009" });
    let patch = json!({ "kind": "inline_patch", "patch_json": "{}" });
    let sha = || nda.sha256.clone();
    for (name, by, of, media, content, hash, size, state, why) in [
        // The NDA's own hash and size, said of another file.
        ("spoofed", me.clone(), &project, "text/plain", at(&evil), sha(), nda.size, "committed", "not the one the revision says"),
        ("spoofed-hash", me.clone(), &project, "text/plain", at(&evil), sha(), evil.size, "committed", "not the one the revision says"),
        ("spoofed-size", me.clone(), &project, "text/plain", at(&nda), sha(), nda.size + 1, "committed", "not the one the revision says"),
        ("pdf", me.clone(), &project, "application/pdf", at(&nda), sha(), nda.size, "committed", "is not shown whole"),
        ("proposed", me.clone(), &project, "text/plain", at(&nda), sha(), nda.size, "proposed", "not committed"),
        ("gone", me.clone(), &project, "text/plain", missing, sha(), nda.size, "committed", "not one this thread may read, or is no longer kept"),
        // Kept, and saying just what the document does, but not this
        // thread's to read: refused in the words of one that is gone.
        ("uncarried", me.clone(), &project, "text/plain", at(&uncarried), sha(), nda.size, "committed", "not one this thread may read, or is no longer kept"),
        ("walled", me.clone(), &project, "text/plain", at(&walled), sha(), nda.size, "committed", "not one this thread may read, or is no longer kept"),
        // What the app draws, by its type or by its name, is not shown whole.
        ("markdown", me.clone(), &project, "text/markdown", at(&nda), sha(), nda.size, "committed", "is not shown whole"),
        ("x-markdown", me.clone(), &project, "text/x-markdown; charset=utf-8", at(&nda), sha(), nda.size, "committed", "is not shown whole"),
        ("NDA.md", me.clone(), &project, "text/plain", at(&nda), sha(), nda.size, "committed", "by its extension"),
        ("NDA.HTML", me.clone(), &project, "text/plain", at(&nda), sha(), nda.size, "committed", "by its extension"),
        ("NDA.mmd", me.clone(), &project, "text/plain", at(&nda), sha(), nda.size, "committed", "by its extension"),
        ("patch", me.clone(), &project, "text/plain", patch, sha(), nda.size, "committed", "not kept by the hub"),
        ("latin", me.clone(), &project, "text/plain", at(&latin), latin.sha256.clone(), latin.size, "committed", "not UTF-8"),
        ("blank", me.clone(), &project, "text/plain", at(&blank), blank.sha256.clone(), blank.size, "committed", "is empty"),
        ("elsewhere", member(&owner), &elsewhere, "text/plain", at(&nda), sha(), nda.size, "committed", "own project"),
    ] {
        let pin = make(name, by, of, media, None, content, hash, size, state).await;
        let said = read(&pin).await.expect_err(name);
        assert!(said.contains(why), "{name}: {said}");
    }
    // A name that says nothing, from a machine's file that does.
    let node = created(send(member(&owner), "node.pair", json!({ "name": "Studio", "public_key": crate::keys::digest("a-studios-key") })).await);
    for (name, path, fits) in [("NDA", "/work/nda.md", false), ("Acme NDA", "/work/nda.txt", true), ("Mutual NDA", "/work.md/nda", true)] {
        let source = json!({ "kind": "node", "node": node, "path": path });
        let pin = make(name, member(&owner), &project, "text/plain", Some(source), at(&nda), sha(), nda.size, "committed").await;
        assert_eq!(read(&pin).await.is_ok(), fits, "{path}: {:?}", read(&pin).await);
    }
    // Shown as it is, a text hides nothing, whatever a preview would.
    let plain = make("plain", me.clone(), &project, "text/plain", None, at(&hidden), hidden.sha256.clone(), hidden.size, "committed").await;
    assert!(read(&plain).await.is_ok(), "{:?}", read(&plain).await);
    // Another's revision, and one put away.
    let other = make("other", me.clone(), &project, "text/plain", None, at(&nda), sha(), nda.size, "committed").await;
    assert!(read(&(good.0.clone(), other.1.clone())).await.unwrap_err().contains("no such revision"));
    send(me.clone(), "deliverable.archive", json!({ "deliverable": other.0 })).await;
    assert!(read(&other).await.unwrap_err().contains("archived"));

    // Through the approvals of the thread: each pinned revision, and only those.
    let mut need = need(PANDADOC, "documents_send", &json!({ "document_id": "doc-1" }));
    let part = |deliverable: Value| {
        let mut part = serde_json::to_value(signed("Send the NDA", &[("dana@example.com", "Client", Some(1))], &[])).unwrap();
        part["deliverables"] = json!([deliverable]);
        part
    };
    for deliverable in [json!({ "deliverable": good.0, "revision": good.1 }), json!({ "deliverable": good.0 })] {
        let Output::Raised { ask } = send(me.clone(), "ask.raise", json!({ "thread": thread, "title": "Send it?", "context": "The agent wants to send a document for signature; approving lets it send this one once, declining stops it.", "blocking": false, "parts": [part(deliverable)] })).await else { panic!("not raised") };
        send(member(&owner), "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" } })).await;
    }
    resolve_pinned_deliverables(&way, &thread, &mut need).await.unwrap();
    let held = &need.hosted.as_ref().unwrap().pinned_deliverables;
    assert_eq!((held.len(), held.get(&good).map(Result::is_ok)), (1, Some(true)), "{held:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn h4_stripe_reads_a_currency_in_its_parameters_alone() {
    let payout = |more: Value, parameters: Value| {
        let mut args = write("PostPayouts", parameters);
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let ask = |args: &Value, facts: &[(&str, &str)]| fits(&stripe_yes("Pay out December", "jpy", Some(4_900), facts), STRIPE, "stripe_api_write", args);
    assert_eq!(ask(&payout(json!({}), json!({ "amount": 4900, "currency": "jpy" })), &[]), Ok(()));
    let beside = payout(json!({ "currency": "jpy" }), json!({ "amount": 4900 }));
    no(ask(&beside, &[]), "`Currency`: `jpy`");
    no(ask(&beside, &[("Currency", "jpy")]), "in `currency` inside `parameters`");
    // Its own word counts, whatever stands beside it.
    let both = payout(json!({ "currency": "jpy" }), json!({ "amount": 4900, "currency": "usd" }));
    no(ask(&both, &[("Currency", "jpy")]), "currency `USD` is not the approved `JPY`");
    let usd = payout(json!({}), json!({ "amount_usd": 4900 }));
    assert!(fits(&stripe_yes("Pay out December", "usd", Some(4_900), &[]), STRIPE, "stripe_api_write", &usd).is_err());
    // As deep as Stripe has it.
    let link = write("PostPaymentLinks", json!({ "line_items": [{ "quantity": 1, "price_data": { "currency": "jpy", "unit_amount": 4900 } }] }));
    assert_eq!(fits(&stripe_yes("Create a payment link", "jpy", Some(4_900), &[]), STRIPE, "stripe_api_write", &link), Ok(()));
    // What a record is labelled with is no currency of the call's.
    no(ask(&payout(json!({}), json!({ "amount": 4900, "metadata": { "currency": "jpy" } })), &[]), "in `currency` inside `parameters`");
    // A price's other currencies are ones it says too, never added to its own.
    for other in ["usd", "jpy"] {
        let price = write("PostPrices", json!({ "product": "prod_1", "currency": "eur", "unit_amount": 1000, "currency_options": { other: { "unit_amount": 1000 } } }));
        for total in [1_000, 2_000] {
            no(fits(&stripe_yes("Run PostPrices", "eur", Some(total), &[("Product", "prod_1")]), STRIPE, "stripe_api_write", &price), &format!("currency `{}` is not the approved `EUR`", other.to_uppercase()));
        }
    }
    // They prove nothing of the amount beside them, wherever they stand, and
    // outside the operation's own parameters say nothing at all.
    for currency in ["usd", "jpy"] {
        let bare = json!({ currency: {} });
        for (more, parameters) in [
            (json!({ "currency_options": bare }), json!({ "amount": 4900 })),
            (json!({ "options": { "currency_options": bare } }), json!({ "amount": 4900 })),
            (json!({}), json!({ "amount": 4900, "currency_options": bare })),
            (json!({}), json!({ "amount": 4900, "unrelated": { "currency_options": bare } })),
            (json!({}), json!({ "amount": 4900, "metadata": { "currency_options": bare } })),
        ] {
            let args = payout(more, parameters);
            // Each value it asks for is given, so the currency alone is left.
            let asked: Vec<(String, String)> = need(STRIPE, "stripe_api_write", &args).hosted.unwrap().asked.iter().map(|f| (f.label.clone(), f.values.iter().cloned().collect::<Vec<_>>().join(", "))).collect();
            let facts: Vec<(&str, &str)> = asked.iter().map(|(label, value)| (label.as_str(), value.as_str())).collect();
            no(fits(&yes(STRIPE, "Pay out December", currency, Some(4_900), &facts), STRIPE, "stripe_api_write", &args), "in `currency` inside `parameters`");
        }
    }
    let beside = payout(json!({ "currency_options": { "usd": {} } }), json!({ "amount": 4900, "currency": "jpy" }));
    assert_eq!(ask(&beside, &[]), Ok(()), "what Stripe never reads is no currency of the call's");
    // Where no operation is named either.
    for tool in ["stripe_api_write", "stripe_api_read"] {
        assert_eq!(need(STRIPE, tool, &json!({ "parameters": { "currency": "usd" } })).hosted.unwrap().said_in, IN_PARAMETERS, "{tool}");
    }
}

#[test]
fn h4_a_tool_of_two_ways_is_told_in_any_spelling() {
    for (op, said) in [("approveOrRejectBill", "approve"), ("approve_or_reject_bill", "approve"), ("ApproveOrRejectBill", "APPROVE"), ("lockOrUnlockCard", "lockCard")] {
        let args = json!({ "actionType": said });
        let (own, other) = if op.starts_with("lock") { ("Lock", "Unlock") } else { ("Approve", "Reject") };
        assert!(runs(&format!("Run {op}"), op, &args), "{op}");
        assert!(runs(&format!("{own} it with {op}"), op, &args), "{op}");
        assert!(!runs(&format!("{other} it with {op}"), op, &args), "{op}");
        assert!(!runs(&format!("Run {op} to {} it", other.to_lowercase()), op, &args), "{op}");
    }
    let args = json!({ "action": "reject", "id": "b-1" });
    let ask = |action: &str| fits(&yes(BREX, action, "USD", None, &[("ID", "b-1"), ("Action", "reject")]), BREX, "approveOrRejectThing", &args);
    no(ask("Approve it with approveOrRejectThing"), "the way this call does");
    assert_eq!(ask("Reject it with approveOrRejectThing"), Ok(()));
}

#[test]
fn h4_stripes_plain_writes_are_done_when_their_record_says_so() {
    let ends = |operation: &str, parameters: Value, record: Value| answered(&need(STRIPE, "stripe_api_write", &write(operation, parameters)), &json!({ "content": [{ "type": "text", "text": record.to_string() }] }).to_string(), false);
    for (operation, object, says) in STRIPE_PLAIN {
        // However the call writes its operation.
        let of = |record: Value| {
            let [own, low, high] = [operation.to_owned(), operation.to_lowercase(), operation.to_uppercase()].map(|op| ends(&op, json!({}), record.clone()));
            assert_eq!((low, high), (own, own), "{operation}: {record}");
            own
        };
        let done = match says {
            Says::Made => json!({ "id": "x_1", "object": object }),
            Says::Deleted => json!({ "id": "x_1", "object": object, "deleted": true }),
            Says::Status { done, .. } => json!({ "id": "x_1", "object": object, "status": done[0] }),
        };
        assert_eq!(of(done.clone()), Ended::Done, "{operation}");
        let with = |key: &str, value: Value| {
            let mut record = done.clone();
            record[key] = value;
            record
        };
        assert_eq!(of(with("object", json!("refund"))), Ended::Unknown, "{operation}: another record");
        assert_eq!(of(with("id", Value::Null)), Ended::Unknown, "{operation}: no id");
        match says {
            Says::Made => assert_eq!(of(with("deleted", json!(true))), Ended::Unknown, "{operation}: made, and gone"),
            Says::Deleted => {
                assert_eq!(need(STRIPE, "stripe_api_write", &write(&operation.to_lowercase(), json!({}))).effect, OFF, "{operation}");
                for deleted in [json!(false), json!("true"), Value::Null] {
                    assert_eq!(of(with("deleted", deleted)), Ended::Unknown, "{operation}: not gone");
                }
            }
            Says::Status { .. } => assert_eq!(of(with("status", json!("brand_new"))), Ended::Unknown, "{operation}"),
        }
    }
    // Told by its own setting, whatever else is called the same.
    let twice = json!({ "customer": "cus_1", "confirm": true, "payment_method_options": { "card": { "confirm": false } } });
    assert_eq!(ends("PostSetupIntents", twice, json!({ "id": "seti_1", "object": "setup_intent", "status": "requires_payment_method" })), Ended::Unknown);
    // One confirmed as it is made is not done until it is set up.
    let setup = |confirm: Value, status: &str| ends("PostSetupIntents", json!({ "customer": "cus_1", "confirm": confirm }), json!({ "id": "seti_1", "object": "setup_intent", "status": status }));
    for (confirm, status, want) in [(json!(false), "requires_payment_method", Ended::Done), (json!(true), "requires_payment_method", Ended::Unknown), (json!(true), "requires_action", Ended::Pending), (json!("true"), "succeeded", Ended::Done), (json!(true), "canceled", Ended::Failed)] {
        assert_eq!(setup(confirm.clone(), status), want, "{confirm} {status}");
    }
}
