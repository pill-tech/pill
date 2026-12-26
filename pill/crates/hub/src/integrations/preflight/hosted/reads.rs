//! Every read of the hosted servers that passes unheld, by its exact name
//! (as [`super::matched`] folds it), from each server's own published list as
//! read on 2026-12-25. A name that only looks like a read (`get_card_pan`) is
//! not here, so it is held. A tool a server adds later is held until it is
//! reviewed and added.

/// <https://docs.stripe.com/mcp>; `stripe_api_read` is told by its operation.
pub(super) const STRIPE: [&str; 10] = [
    "get_balance_summary", "get_stripe_account_info", "list_available_accounts_or_orgs", "manage_stripe_accounts", "search_stripe_documentation",
    "stripe_analytics", "stripe_api_details", "stripe_api_search", "stripe_directory_search", "stripe_implementation_planner",
];

/// <https://developers.pandadoc.com/docs/mcp-tools>, the tools whose effect is Reads.
pub(super) const PANDADOC: [&str; 31] = [
    "catalog_categories_search", "catalog_category_get", "catalog_category_tree", "catalog_item_get", "catalog_items_search", "contacts_list",
    "contacts_search", "documents_audit_trail_get", "documents_comments_list", "documents_content_get", "documents_details_get", "documents_download",
    "documents_list", "documents_metadata_batch_get", "documents_search", "documents_status_get", "documents_suggestions_list",
    "documents_summary_get", "documents_view", "fetch", "html_design_validate", "search", "skills_get", "skills_list", "templates_details_get",
    "templates_folders_list", "templates_list", "templates_list_v2", "view_file_upload_widget", "whoami", "workspace_metadata_fields_list",
];

/// <https://github.com/paypal/agent-toolkit>, whose tools PayPal's server names alike.
pub(super) const PAYPAL: [&str; 18] = [
    "generate_invoice_number", "generate_invoice_qr_code", "get_dispute", "get_invoice", "get_merchant_insights", "get_order", "get_recurring_series",
    "get_refund", "get_shipment_tracking", "list_disputes", "list_invoices", "list_products", "list_subscription_plans", "list_transactions",
    "search_invoicing", "show_product_details", "show_subscription_details", "show_subscription_plan_details",
];

/// <https://docs.mercury.com/docs/supported-tools-on-mercury-mcp>, its Read tools.
pub(super) const MERCURY: [&str; 84] = [
    "get_account", "get_account_cards", "get_account_statements", "get_accounts", "get_approval_request", "get_attachment", "get_books_balance_sheet",
    "get_books_bill", "get_books_bills", "get_books_cash_flow", "get_books_categorization_rules", "get_books_closes", "get_books_instances",
    "get_books_integrations", "get_books_invoice", "get_books_invoices", "get_books_ledger", "get_books_ledger_balances", "get_books_ledgers",
    "get_books_line_entries", "get_books_payroll_run", "get_books_payroll_runs", "get_books_profit_and_loss", "get_books_source_accounts",
    "get_books_tag_groups", "get_books_tags", "get_books_transaction", "get_books_transactions", "get_budget", "get_budget_expenditures",
    "get_budget_members", "get_card", "get_cashflow_summary", "get_credit_account_statements", "get_current_date", "get_customer", "get_invest",
    "get_invest_activity", "get_invoice", "get_invoice_attachment", "get_organization", "get_receipt", "get_recipient", "get_recipient_invite",
    "get_recipients", "get_reimbursement", "get_safe_request", "get_safe_requests", "get_send_money_approval_request", "get_spend_request",
    "get_spend_request_settings", "get_task", "get_transaction", "get_transaction_by_id", "get_transfer_money_approval_request", "get_treasury",
    "get_treasury_statements", "get_treasury_transactions", "get_user", "get_users", "get_webhook", "get_webhooks", "list_approval_requests",
    "list_books_journal_entries", "list_budgets", "list_cards", "list_categories", "list_credit", "list_customers", "list_invoice_attachments",
    "list_invoice_payments", "list_invoices", "list_merchants", "list_products", "list_receipts", "list_recipient_invites",
    "list_recipients_attachments", "list_reimbursements", "list_send_money_approval_requests", "list_spend_requests", "list_tasks",
    "list_transactions", "list_transfer_money_approval_requests", "retrieve_books_journal_entry",
];

/// <https://api.ramp.com/v1/public/agent-tools/spec>, the tools marked read-only, and
/// a purchase order's PDF link.
pub(super) const RAMP: [&str; 203] = [
    "answer_policy_question", "booking_cancellation_details", "booking_modification_details", "data_ai_index_get_adoption",
    "data_ai_index_get_adoption_by_sector", "data_ai_index_get_adoption_by_size", "data_ai_index_get_metric", "data_rate_compare_vendors",
    "data_rate_get_category_summary", "data_rate_get_category_vendors", "data_rate_get_vendor_profile", "data_rate_list_categories",
    "data_rate_resolve_vendor", "departments", "estimate_mileage_reimbursement", "estimate_per_diem_amount", "explain_spend_not_on_budget",
    "find_procurement_deflection_matches", "get_1099_filing_quote", "get_account_balance_history", "get_accounting_field_refresh_status",
    "get_ach_originator_whitelist", "get_agent_card_funds", "get_agreement_price_benchmarks", "get_ai_coding_settings", "get_ai_spend_limits",
    "get_ai_token_spend_aggregates", "get_ai_token_spend_connections", "get_ai_token_spend_current_spend", "get_ai_token_spend_filter_options",
    "get_airline_check_in_url", "get_airline_credits", "get_application_details", "get_application_invites", "get_application_status",
    "get_approval_chain_details", "get_approval_group", "get_attention_feed", "get_authorized_businesses", "get_bill_amount_summary",
    "get_bill_comments", "get_bill_details", "get_bill_history", "get_bill_invoices", "get_bill_metrics", "get_bill_pay_allowed_payment_methods",
    "get_bill_pay_default_accounts", "get_bill_pay_settings", "get_bill_status", "get_bills_for_approval", "get_blank_canvas_condition_fields",
    "get_blank_canvas_workflow_block_graph", "get_blank_canvas_workflow_graph", "get_booking_details", "get_booking_request",
    "get_booking_service_status", "get_bookings", "get_business_statement_date", "get_candidate_trips_for_transaction", "get_card_statement_balance",
    "get_contract_renewal_brief", "get_credit_limit_info", "get_decline_explanation", "get_delegated_travelers", "get_draft_bill_details",
    "get_employee_submission_policy_requirements", "get_erp_connection_status", "get_expense_workflow_context",
    "get_fields_to_request_from_spend_program", "get_financial_plan", "get_financial_plan_dimensions", "get_financial_plan_skill",
    "get_financial_plan_spend_context", "get_flight_booking_locations", "get_full_transaction_metadata", "get_funds",
    "get_hotel_card_authorization_stays", "get_hotel_rates", "get_investment_account_balance", "get_latest_sync",
    "get_managed_portfolio_account_balance", "get_missing_items_by_user", "get_more_tools", "get_my_ai_token_spend_aggregates",
    "get_office_locations", "get_org_chart", "get_outstanding_reimbursements_by_currency", "get_pending_request_items", "get_pending_travel_requests",
    "get_plugin_marketplace_status", "get_policy_details", "get_policy_workflow_body", "get_purchase_order_details",
    "get_purchase_order_download_link", "get_purchase_order_line_item_tracking_categories", "get_ramp_business_account_balance",
    "get_receipt_details", "get_recurring_bill", "get_reimbursement_receipts", "get_reimbursements", "get_reimbursements_for_approval",
    "get_remaining_budget_amount", "get_requests_to_review", "get_rewards_summary", "get_rfx_detail", "get_rfx_grading_overview",
    "get_rfx_response_summary", "get_rfx_vendor_responses", "get_router_settings", "get_simplified_user_detail", "get_sourcing_event_context",
    "get_sync_commit_failure_details", "get_sync_errors", "get_tracking_categories", "get_tracking_category_options", "get_transaction_missing_items",
    "get_transaction_suggested_memos", "get_transactions", "get_travel_booking_access", "get_travel_preferences", "get_traveler_passport",
    "get_traveler_profile", "get_treasury_balance_history", "get_treasury_document_link", "get_treasury_documents_download_link", "get_trips",
    "get_unified_request_details", "get_user_per_diem_status", "get_user_recent_reimbursements", "get_user_trips", "get_vendor_agreement",
    "get_vendor_banking_details", "get_vendor_credits", "get_vendor_details", "get_vendor_document_bulk_status", "get_vendor_documents",
    "get_vendor_erp_sync_settings", "get_vendor_memory_file", "get_vendor_settings", "get_vendor_sku_benchmarks", "get_wallet_transfer_details",
    "list_1099_box_mapping_rules", "list_1099_vendors", "list_accounts_receivable_customers", "list_accounts_receivable_products", "list_bills",
    "list_budgets", "list_business_accounts", "list_business_entities", "list_cards", "list_financial_plan_spend", "list_financial_plans",
    "list_my_router_requests", "list_pending_wallet_approvals", "list_policies", "list_procurement_request_access", "list_requestable_spend_intents",
    "list_router_api_keys", "list_router_members", "list_router_workloads", "list_sourcing_events", "list_travel_policies",
    "list_traveler_loyalty_programs", "list_treasury_accounts", "list_treasury_documents", "list_unmatched_receipts", "list_users",
    "list_vendor_agreements", "list_vendor_contacts_by_payee", "list_wallet_transfers", "locations", "merchant_categories",
    "procurement_request_form", "procurement_spend_intents", "reporting_describe_dataset", "reporting_get_field_details",
    "reporting_get_filter_values", "reporting_get_skill", "reporting_list_dataset_fields", "reporting_list_datasets", "reporting_query",
    "reporting_search_catalog", "resolve_approval_target", "search_banking_activity", "search_bills", "search_car_rentals",
    "search_flight_modifications", "search_flights", "search_help_center_snippets", "search_hotel", "search_merchants", "search_procurement_policy",
    "search_purchase_orders", "search_receipts", "search_reimbursements", "search_router_models", "search_unified_requests", "search_user",
    "search_user_reimbursements", "search_vendors", "simulate_policy_workflow_for_expense", "simulate_vendor_edit_approval", "suggest_vendor_owners",
];

/// <https://developer.brex.com/docs/mcp>, the tools not marked Write.
pub(super) const BREX: [&str; 68] = [
    "analytics", "get_account", "get_active_integration", "get_audit_logs", "get_banking_transaction", "get_bill_by_id", "get_billing_group_summary",
    "get_business_account", "get_card_by_id", "get_card_shipping_details", "get_expense_by_id", "get_expense_download_result", "get_expense_policy",
    "get_expense_policy_explanations", "get_expense_suggestions", "get_limit_group_by_id", "get_limit_increase_request_by_id", "get_receipt",
    "get_receipt_integration_status", "get_reimbursement_payout_date", "get_required_documentation", "get_reward_points", "get_spend_limit_by_id",
    "get_user_by_id", "get_user_myself", "get_vendor_by_id", "list_accounting_records", "list_banking_transactions", "list_banking_transactions_v2",
    "list_billing_groups", "list_billing_transactions", "list_bills", "list_bookings", "list_business_accounts", "list_cards",
    "list_cards_shipping_details", "list_comments", "list_cost_centers", "list_departments", "list_employee_card_limits", "list_expense_categories",
    "list_expense_policies", "list_expenses", "list_field_values", "list_fields", "list_integrations", "list_legal_entities", "list_limit_groups",
    "list_limit_increase_requests", "list_locations", "list_merchant_categories", "list_merchants", "list_my_limits", "list_roles", "list_skills",
    "list_spend_limit_members", "list_spend_limit_owners", "list_spend_limits", "list_tasks", "list_titles", "list_trips", "list_users",
    "list_vendors", "load_skills", "prepare_reimbursement_review", "query_expense_analytics", "start_expense_download", "verify_shipping_address",
];
