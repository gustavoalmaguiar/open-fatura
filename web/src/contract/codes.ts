// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import type { Code, Problem } from './types.ts'

/** What any request can have for an answer. */
export const commonCodes = ['invalid_request', 'other_site', 'too_large', 'internal_error', 'try_again', 'company_unavailable'] as const satisfies readonly Code[]

/** What the server says about a text that isn't whole. It still needs the field. */
export const invalidCharacters: Problem & { code: 'invalid_fields' } = {
  "code": "invalid_fields",
  "detail": "Há campos por corrigir.",
  "errors": [
    {
      "code": "invalid_characters",
      "detail": "Tem caracteres que não pode ter. Escreva-o outra vez, sem o colar. Num NIF, use só letras, algarismos e o hífen normal (-).",
      "field": null,
      "line": null,
      "pointer": "",
      "value": null
    }
  ],
  "retry_after": null,
  "status": 422,
  "support_id": null,
  "to_confirm": []
}
