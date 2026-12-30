// SPDX-License-Identifier: AGPL-3.0-or-later
import { t } from '../texts/index.ts'

/** Someone can ask for their NIF in the invoice and say nothing else, and then it's all that says who they are (docs/contrato.md). */
export const whoIs = ({ name, nif }: { name: string | null; nif: string | null }): string => name ?? (nif ? t.draft.customer.nif(nif) : '')
