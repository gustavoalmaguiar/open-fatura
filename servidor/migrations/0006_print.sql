-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Printing a document. Only the first PDF of each one is the original (Despacho n.º 8632/2014,
-- 2.2.15), and the log keeps which ones already have it. The index finds it without reading the whole
-- log of the company, and refuses a second one.
create unique index audit_log_originals on audit_log (company_id, document_id)
    where action = 'printed the original';
