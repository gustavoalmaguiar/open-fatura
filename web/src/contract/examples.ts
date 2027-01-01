// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import type * as T from './types.ts'

type Example<Query, Body, Answer> = {
  path: string
  revision: number | null
  query: Query
  body: Body
  status: number
  answer: Answer
}

/** One of each request, to use the screens without a server. The data is made up. */
export const examples = {
  signIn: {
    "answer": {
      "company_id": "01980000-0000-7000-8000-000000000001",
      "company_name": "Empresa de Exemplo, Lda.",
      "company_nif": "599999993",
      "entry": "5c1f0a9be27d4f3886d1b04c7ae95f12",
      "login": "ana",
      "membership": {
        "role": "admin",
        "user_code": "ana"
      },
      "must_change_password": false
    },
    "body": {
      "login": "ana",
      "password": "uma frase só de exemplo"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/session",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.SignIn, T.Session>,
  signInByNif: {
    "answer": {
      "company_id": "01980000-0000-7000-8000-000000000001",
      "company_name": "Empresa de Exemplo, Lda.",
      "company_nif": "599999993",
      "entry": "5c1f0a9be27d4f3886d1b04c7ae95f12",
      "login": "ana",
      "membership": {
        "role": "admin",
        "user_code": "ana"
      },
      "must_change_password": false
    },
    "body": {
      "login": "ana",
      "nif": "599999993",
      "password": "uma frase só de exemplo"
    },
    "path": "/app/session",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.SignInByNif, T.Session>,
  getSession: {
    "answer": {
      "company_id": "01980000-0000-7000-8000-000000000001",
      "company_name": "Empresa de Exemplo, Lda.",
      "company_nif": "599999993",
      "entry": "5c1f0a9be27d4f3886d1b04c7ae95f12",
      "login": "ana",
      "membership": {
        "role": "admin",
        "user_code": "ana"
      },
      "must_change_password": false
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/session",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Session>,
  signOut: {
    "answer": null,
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/session",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, null, null>,
  getInstallation: {
    "answer": {
      "contact": {
        "email": "apoio@exemplo.pt",
        "name": "Apoio da Empresa de Exemplo",
        "phone": "+351 200 000 000"
      }
    },
    "body": null,
    "path": "/app/installation",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Installation>,
  listSessions: {
    "answer": {
      "items": [
        {
          "company_id": "01980000-0000-7000-8000-000000000001",
          "company_name": "Empresa de Exemplo, Lda.",
          "company_nif": "599999993",
          "entry": "5c1f0a9be27d4f3886d1b04c7ae95f12",
          "login": "ana",
          "membership": {
            "role": "admin",
            "user_code": "ana"
          },
          "must_change_password": false
        }
      ],
      "unanswered": [
        "01980000-0000-7000-8000-000000000002"
      ]
    },
    "body": null,
    "path": "/app/sessions",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Sessions>,
  signOutOfAll: {
    "answer": {
      "unanswered": [
        "01980000-0000-7000-8000-000000000002"
      ]
    },
    "body": null,
    "path": "/app/sessions",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.SignedOutOfAll>,
  aboutCode: {
    "answer": {
      "company_name": "Empresa de Exemplo, Lda.",
      "for": "invitation",
      "name": "Ana Exemplo"
    },
    "body": {
      "code": "0123-4567-89ab-cdef-0123-4567-89ab-cdef"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/codes/about",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.AboutCode, T.CodeUse>,
  redeemCode: {
    "answer": {
      "login": "ana"
    },
    "body": {
      "action": "join",
      "code": "0123-4567-89ab-cdef-0123-4567-89ab-cdef",
      "login": "ana",
      "password": "uma frase só de exemplo"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/codes/redeem",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.RedeemCode, T.RedeemedCode>,
  changePassword: {
    "answer": {
      "entry": "a07b3c5de9f2418c96d4e01f7b28c653"
    },
    "body": {
      "current": "uma frase só de exemplo",
      "new": "outra frase só de exemplo"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/password",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.ChangePassword, T.NewEntry>,
  getCompany: {
    "answer": {
      "address": "Avenida Inventada, 2",
      "cash_vat": false,
      "city": "Porto",
      "email": "geral@empresa.example",
      "email_changed": {
        "at": 1798452780,
        "user_code": "chefe"
      },
      "email_is_from_a_copy": false,
      "equity_due": false,
      "id": "01980000-0000-7000-8000-000000000001",
      "lines": {
        "company": "Sociedade por quotas · Conservatória do Registo Comercial: Porto · Matrícula e NIPC: 599999993 · Capital social 7 500,00 €, realizado 6 000,00 € · Capital próprio 1 200,00 €",
        "registrations": [
          "Número de registo de produtor: embalagens PT01000000",
          "Alvará ou certificado de construção n.º 12345"
        ]
      },
      "name": "Empresa de Exemplo, Lda.",
      "nif": "599999993",
      "particulars": {
        "capital": "7500.00",
        "equity": {
          "half_or_less": "1200.00"
        },
        "in_liquidation": false,
        "kind": "limited_by_quotas",
        "origin": null,
        "paid_in": "6000.00",
        "registrations": [
          {
            "activity": {
              "producer": "packaging"
            },
            "number": "PT01000000"
          },
          {
            "activity": "construction",
            "number": "12345"
          }
        ],
        "registry": "Porto"
      },
      "postal_code": "4000-001",
      "rates_to_review": 2026,
      "revision": 2,
      "role": "admin",
      "stopped": false,
      "time_zone": "Europe/Lisbon",
      "training": true
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Company>,
  changeCompany: {
    "answer": {
      "revision": 3
    },
    "body": {
      "address": "Rua Inventada, 10",
      "city": "Porto",
      "name": "Empresa de Exemplo, Lda.",
      "postal_code": "4000-002",
      "time_zone": "Europe/Lisbon"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001",
    "query": null,
    "revision": 2,
    "status": 200
  } satisfies Example<null, T.ChangeCompany, T.NewRevision>,
  changeCompanyEmail: {
    "answer": {
      "revision": 3
    },
    "body": {
      "email": "faturas@empresa.example"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/email",
    "query": null,
    "revision": 2,
    "status": 200
  } satisfies Example<null, T.ChangeCompanyEmail, T.NewRevision>,
  changeParticulars: {
    "answer": {
      "revision": 3
    },
    "body": {
      "confirms_equity": false,
      "particulars": {
        "capital": "5000.00",
        "equity": {
          "half_or_less": "1200.00"
        },
        "in_liquidation": false,
        "kind": "limited_by_quotas",
        "origin": null,
        "paid_in": "2500.00",
        "registrations": [
          {
            "activity": {
              "producer": "packaging"
            },
            "number": "PT01000000"
          },
          {
            "activity": "construction",
            "number": "12345"
          }
        ],
        "registry": "Porto"
      }
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/particulars",
    "query": null,
    "revision": 2,
    "status": 200
  } satisfies Example<null, T.ChangeParticulars, T.NewRevision>,
  reviewRates: {
    "answer": null,
    "body": {
      "year": 2026
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/rates/review",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, T.ReviewRates, null>,
  listPeople: {
    "answer": {
      "invitations": [
        {
          "ends_at": 1798712100,
          "id": "01980000-0000-7000-d100-000000000001",
          "name": "Carla Exemplo",
          "role": "reader",
          "user_code": "contabilidade"
        }
      ],
      "items": [
        {
          "can_sign_in": true,
          "has_left": false,
          "id": "01980000-0000-7000-d000-000000000001",
          "invited_by": null,
          "joined_at": 1796119200,
          "name": "Ana Exemplo",
          "revision": 1,
          "role": "admin",
          "user_code": "ana"
        },
        {
          "can_sign_in": true,
          "has_left": false,
          "id": "01980000-0000-7000-d000-000000000002",
          "invited_by": "ana",
          "joined_at": 1796205600,
          "name": "Bia Exemplo",
          "revision": 1,
          "role": "member",
          "user_code": "bia"
        },
        {
          "can_sign_in": false,
          "has_left": true,
          "id": "01980000-0000-7000-d000-000000000003",
          "invited_by": "ana",
          "joined_at": 1793700000,
          "name": "Rui Exemplo",
          "revision": 2,
          "role": "member",
          "user_code": "rui"
        }
      ]
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/people",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.People>,
  invitePerson: {
    "answer": {
      "code": "0123-4567-89ab-cdef-0123-4567-89ab-cdef",
      "ends_at": 1798712100
    },
    "body": {
      "name": "Carla Exemplo",
      "role": "reader",
      "user_code": "contabilidade"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/invitations",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.InvitePerson, T.NewCode>,
  withdrawInvitation: {
    "answer": null,
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/invitations/01980000-0000-7000-d100-000000000001",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, null, null>,
  changePerson: {
    "answer": {
      "revision": 2
    },
    "body": {
      "name": "Bia Exemplo",
      "role": "admin"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/people/01980000-0000-7000-d000-000000000002",
    "query": null,
    "revision": 1,
    "status": 200
  } satisfies Example<null, T.ChangePerson, T.NewRevision>,
  removePerson: {
    "answer": null,
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/people/01980000-0000-7000-d000-000000000002",
    "query": null,
    "revision": 1,
    "status": 204
  } satisfies Example<null, null, null>,
  offerRecovery: {
    "answer": {
      "code": "0123-4567-89ab-cdef-0123-4567-89ab-cdef",
      "ends_at": 1798539300
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/people/01980000-0000-7000-d000-000000000002/recovery",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.NewCode>,
  requireNewPassword: {
    "answer": null,
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/people/01980000-0000-7000-d000-000000000002/new-password",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, null, null>,
  listSeries: {
    "answer": {
      "items": [
        {
          "cash_vat": false,
          "code": "FORMACAO",
          "id": "01980000-0000-7000-9000-000000000001",
          "kind": "FT",
          "training": true
        },
        {
          "cash_vat": false,
          "code": "FORMACAO",
          "id": "01980000-0000-7000-9000-000000000003",
          "kind": "RG",
          "training": true
        }
      ],
      "to_create": {
        "asks_if_used": "never",
        "codes": [
          {
            "code": "FORM2027",
            "kind": "FT"
          },
          {
            "code": "FORM2027",
            "kind": "FR"
          },
          {
            "code": "FORM2027",
            "kind": "NC"
          },
          {
            "code": "FORM2027",
            "kind": "ND"
          },
          {
            "code": "FORM2027",
            "kind": "RG"
          }
        ]
      }
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/series",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.SeriesList>,
  createSeries: {
    "answer": {
      "cash_vat": false,
      "code": "FORM2027",
      "id": "01980000-0000-7000-9000-000000000005",
      "kind": "NC",
      "training": true
    },
    "body": {
      "code": "FORM2027",
      "confirms_never_used": false,
      "kind": "NC",
      "validation_code": null
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/series/01980000-0000-7000-9000-000000000005",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.CreateSeries, T.Series>,
  listCustomers: {
    "answer": {
      "approximate": false,
      "items": [
        {
          "address": "Rua Inventada, 1",
          "city": "Lisboa",
          "code": "C1",
          "country": "PT",
          "id": "01980000-0000-7000-b000-000000000001",
          "is_taxable_person": true,
          "name": "Cliente de Exemplo, Lda.",
          "nif": "599999993",
          "postal_code": "1000-001"
        },
        {
          "address": null,
          "city": null,
          "code": "3",
          "country": null,
          "id": "01980000-0000-7000-b000-000000000003",
          "is_taxable_person": false,
          "name": null,
          "nif": "123456789",
          "postal_code": null
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers",
    "query": {
      "after": null,
      "limit": 50,
      "q": null
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.Search, null, T.Found<T.Customer>>,
  getCustomer: {
    "answer": {
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "code": "C1",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "is_taxable_person": true,
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "has_documents": false,
      "revision": 3,
      "warnings": []
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000001",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.SavedCustomer>,
  saveCustomer: {
    "answer": {
      "customer": {
        "address": null,
        "city": null,
        "code": "2",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000002",
        "is_taxable_person": null,
        "name": "Pessoa de Exemplo",
        "nif": null,
        "postal_code": null
      },
      "has_documents": false,
      "revision": 2,
      "warnings": [
        {
          "code": "customer_without_nif",
          "detail": "A fatura precisa do NIF se o cliente for empresa ou tiver atividade aberta.",
          "field": "nif",
          "line": null,
          "pointer": "/nif",
          "value": null
        },
        {
          "code": "customer_without_address",
          "detail": "A fatura precisa da morada se o cliente for empresa ou tiver atividade aberta.",
          "field": "address",
          "line": null,
          "pointer": "/address",
          "value": null
        }
      ]
    },
    "body": {
      "address": null,
      "city": null,
      "code": null,
      "country": "PT",
      "is_taxable_person": null,
      "name": "Pessoa de Exemplo",
      "nif": null,
      "postal_code": null
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000002",
    "query": null,
    "revision": 1,
    "status": 200
  } satisfies Example<null, T.SaveCustomer, T.SavedCustomer>,
  getCustomerEmail: {
    "answer": {
      "answer": {
        "at": 1798452900,
        "said": "writing",
        "user_code": "ana"
      },
      "email": "faturas@cliente.example",
      "is_from_a_copy": false,
      "revision": 2
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000001/email",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.CustomerEmail>,
  saveCustomerEmail: {
    "answer": {
      "answer": {
        "at": 1798452900,
        "said": "writing",
        "user_code": "ana"
      },
      "email": "faturas@cliente.example",
      "is_from_a_copy": false,
      "revision": 2
    },
    "body": {
      "answer": "writing",
      "email": "faturas@cliente.example"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000001/email",
    "query": null,
    "revision": 1,
    "status": 200
  } satisfies Example<null, T.SaveCustomerEmail, T.CustomerEmail>,
  listCustomerEmails: {
    "answer": {
      "items": [
        {
          "answer": "writing",
          "at": 1798452900,
          "email": "faturas@cliente.example",
          "erased": null,
          "revision": 2,
          "user_code": "ana"
        },
        {
          "answer": "not_asked",
          "at": 1798366500,
          "email": null,
          "erased": {
            "at": 1798453000,
            "because": "never_accepted",
            "user_code": "ana"
          },
          "revision": 1,
          "user_code": "ana"
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000001/email/changes",
    "query": {
      "after": null,
      "limit": null
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.List, null, T.Page<T.CustomerEmailChange>>,
  eraseCustomerEmail: {
    "answer": null,
    "body": {
      "because": "never_accepted",
      "revision": 1
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/customers/01980000-0000-7000-b000-000000000001/email/erase",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, T.EraseCustomerEmail, null>,
  listProducts: {
    "answer": {
      "approximate": false,
      "items": [
        {
          "code": "HORA",
          "description": "Hora de consultoria",
          "id": "01980000-0000-7000-c000-000000000001",
          "kind": "S",
          "unit": "h",
          "usual": {
            "exemption_code": null,
            "unit_price": "50",
            "vat_category": "NOR"
          }
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/products",
    "query": {
      "after": null,
      "limit": 50,
      "q": "hora"
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.Search, null, T.Found<T.ListedProduct>>,
  getProduct: {
    "answer": {
      "dropped_price": null,
      "has_documents": true,
      "product": {
        "code": "HORA",
        "description": "Hora de consultoria",
        "id": "01980000-0000-7000-c000-000000000001",
        "kind": "S",
        "unit": "h"
      },
      "revision": 2,
      "usual": {
        "exemption_code": null,
        "unit_price": "50",
        "vat_category": "NOR"
      }
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/products/01980000-0000-7000-c000-000000000001",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.SavedProduct>,
  proposeLine: {
    "answer": {
      "date": "2026-12-28",
      "ended_exemption": null,
      "price_options": [
        {
          "changed_on": null,
          "sale": {
            "date": "2026-12-28",
            "discount_percent": "10",
            "document": {
              "document_number": "FT FORMACAO/7",
              "id": "01980000-0000-7000-a000-000000000001"
            },
            "exemption_code": null,
            "quantity": "10",
            "tax_region": "PT",
            "unit": "h",
            "unit_price": "45.00",
            "vat_category": "NOR",
            "vat_percent": "23"
          },
          "source": "last_sale",
          "unit_price": "45.00"
        },
        {
          "changed_on": "2026-12-28",
          "sale": null,
          "source": "record",
          "unit_price": "50"
        }
      ],
      "tax_point_date": "2026-12-28",
      "usual": {
        "exemption_code": null,
        "unit_price": "50",
        "vat_category": "NOR"
      },
      "vat_options": [
        {
          "changed_on": null,
          "exemption_code": null,
          "exemption_mention": null,
          "sale": {
            "date": "2026-12-28",
            "discount_percent": "10",
            "document": {
              "document_number": "FT FORMACAO/7",
              "id": "01980000-0000-7000-a000-000000000001"
            },
            "exemption_code": null,
            "quantity": "10",
            "tax_region": "PT",
            "unit": "h",
            "unit_price": "45.00",
            "vat_category": "NOR",
            "vat_percent": "23"
          },
          "source": "last_sale",
          "tax_region": "PT",
          "vat_category": "NOR",
          "vat_percent": "23"
        }
      ]
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/products/01980000-0000-7000-c000-000000000001/proposal",
    "query": {
      "customer_id": "01980000-0000-7000-b000-000000000001",
      "date": "2026-12-28",
      "tax_point_date": null
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.ProposeLine, null, T.LineProposal>,
  saveProduct: {
    "answer": {
      "dropped_price": null,
      "has_documents": true,
      "product": {
        "code": "HORA",
        "description": "Hora de consultoria",
        "id": "01980000-0000-7000-c000-000000000001",
        "kind": "S",
        "unit": "hora"
      },
      "revision": 3,
      "usual": {
        "exemption_code": null,
        "unit_price": "55",
        "vat_category": "NOR"
      }
    },
    "body": {
      "code": null,
      "description": "Hora de consultoria",
      "kind": "S",
      "unit": "hora",
      "usual": {
        "exemption_code": null,
        "unit_price": "55",
        "vat_category": "NOR"
      }
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/products/01980000-0000-7000-c000-000000000001",
    "query": null,
    "revision": 2,
    "status": 200
  } satisfies Example<null, T.SaveProduct, T.SavedProduct>,
  listDrafts: {
    "answer": {
      "items": [
        {
          "changed_at": 1798452900,
          "changed_by": {
            "kind": "person",
            "name": "ana"
          },
          "corrects": null,
          "created_by": {
            "kind": "person",
            "name": "ana"
          },
          "customer_missing": false,
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": null,
          "id": "01980000-0000-7000-a000-000000000001",
          "lines": 2,
          "revision": 4,
          "series_id": "01980000-0000-7000-9000-000000000001"
        },
        {
          "changed_at": null,
          "changed_by": null,
          "corrects": "FT FORMACAO/6",
          "created_by": null,
          "customer_missing": false,
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": null,
          "id": "01980000-0000-7000-a000-000000000002",
          "lines": 1,
          "revision": 1,
          "series_id": "01980000-0000-7000-9000-000000000002"
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts",
    "query": {
      "after": null,
      "limit": null
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.List, null, T.Page<T.DraftSummary>>,
  getDraft: {
    "answer": {
      "cash_vat": false,
      "changed_at": 1798452900,
      "changed_by": {
        "kind": "person",
        "name": "ana"
      },
      "corrects": null,
      "created_by": {
        "kind": "person",
        "name": "ana"
      },
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "code": "C1",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "is_taxable_person": true,
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "customer_missing": false,
      "date": null,
      "fingerprint": "5f1d7a84db00d2fce00b31a7fc73224f1d5f0a0d4c1b8e6f3a9c2b7d8e4f6a10",
      "id": "01980000-0000-7000-a000-000000000001",
      "lines": [
        {
          "corrects": null,
          "description": null,
          "discount_percent": "0",
          "exemption_code": null,
          "product": {
            "code": "HORA",
            "description": "Hora de consultoria",
            "id": "01980000-0000-7000-c000-000000000001",
            "kind": "S",
            "unit": "h"
          },
          "quantity": "10",
          "tax_point_date": null,
          "tax_region": "PT",
          "unit_price": "45.00",
          "units_returned": null,
          "vat_category": "NOR",
          "vat_correction": null,
          "vat_percent": "23"
        },
        {
          "corrects": null,
          "description": "Livro técnico, 2.ª edição",
          "discount_percent": "10",
          "exemption_code": null,
          "product": {
            "code": "LIVRO",
            "description": "Livro técnico",
            "id": "01980000-0000-7000-c000-000000000002",
            "kind": "P",
            "unit": "un"
          },
          "quantity": "2",
          "tax_point_date": "2026-12-20",
          "tax_region": "PT",
          "unit_price": "19.905",
          "units_returned": null,
          "vat_category": "RED",
          "vat_correction": null,
          "vat_percent": "6"
        }
      ],
      "payments": [],
      "revision": 4,
      "series_id": "01980000-0000-7000-9000-000000000001",
      "today": "2026-12-28",
      "waives_withholding": false,
      "withholdings": []
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000001",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Draft>,
  saveDraft: {
    "answer": {
      "changed_at": 1798452900,
      "id": "01980000-0000-7000-a000-000000000001",
      "revision": 4
    },
    "body": {
      "customer": {
        "record": "01980000-0000-7000-b000-000000000001"
      },
      "date": null,
      "lines": [
        {
          "description": null,
          "discount_percent": "0",
          "exemption_code": null,
          "product_id": "01980000-0000-7000-c000-000000000001",
          "quantity": "10",
          "tax_point_date": null,
          "tax_region": "PT",
          "unit_price": "45.00",
          "vat_category": "NOR",
          "vat_percent": "23"
        },
        {
          "description": "Livro técnico, 2.ª edição",
          "discount_percent": "10",
          "exemption_code": null,
          "product_id": "01980000-0000-7000-c000-000000000002",
          "quantity": "2",
          "tax_point_date": "2026-12-20",
          "tax_region": "PT",
          "unit_price": "19.905",
          "vat_category": "RED",
          "vat_percent": "6"
        }
      ],
      "payments": [],
      "series_id": "01980000-0000-7000-9000-000000000001",
      "waives_withholding": false,
      "withholdings": []
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000001",
    "query": null,
    "revision": 3,
    "status": 200
  } satisfies Example<null, T.SaveDraft, T.SavedDraft>,
  saveNote: {
    "answer": {
      "changed_at": 1798456500,
      "id": "01980000-0000-7000-a000-000000000009",
      "revision": 2
    },
    "body": {
      "correction": {
        "lines": [
          {
            "change": {
              "returned": {
                "unit_value": null
              }
            },
            "description": null,
            "line_number": 1,
            "tax_point_date": null,
            "units": "2"
          },
          {
            "change": {
              "less": {
                "by": "1.50"
              }
            },
            "description": null,
            "line_number": 2,
            "tax_point_date": null,
            "units": "2"
          }
        ]
      },
      "date": null,
      "invoice_id": "01980000-0000-7000-a000-000000000001",
      "reason": "Devolução de 2 horas e desconto",
      "series_id": "01980000-0000-7000-9000-000000000002"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000009/note",
    "query": null,
    "revision": 1,
    "status": 200
  } satisfies Example<null, T.SaveNote, T.SavedDraft>,
  deleteDraft: {
    "answer": null,
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000001",
    "query": null,
    "revision": 4,
    "status": 204
  } satisfies Example<null, null, null>,
  checkDraft: {
    "answer": {
      "date": "2026-12-28",
      "fingerprint": "5f1d7a84db00d2fce00b31a7fc73224f1d5f0a0d4c1b8e6f3a9c2b7d8e4f6a10",
      "invoice_after": null,
      "lines": [
        {
          "corrected_vat": null,
          "net": "450.00"
        },
        {
          "corrected_vat": null,
          "net": "35.83"
        }
      ],
      "problems": [],
      "revision": 4,
      "to_confirm": [
        "clock_behind"
      ],
      "to_receive": null,
      "totals": {
        "gross": "591.48",
        "lines_add_up": true,
        "net": "485.829",
        "settled": null,
        "taxes": [
          {
            "base": "35.829",
            "tax_region": "PT",
            "vat": "2.14974",
            "vat_category": "RED",
            "vat_percent": "6"
          },
          {
            "base": "450.00",
            "tax_region": "PT",
            "vat": "103.50",
            "vat_category": "NOR",
            "vat_percent": "23"
          }
        ],
        "totals_add_up": true,
        "vat": "105.64974"
      },
      "warnings": [
        {
          "code": "clock_behind",
          "detail": "O relógio do servidor está atrasado em relação ao último documento. Confirme que a hora está certa antes de continuar.",
          "field": null,
          "line": null,
          "pointer": "",
          "value": null
        }
      ]
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000001/check",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.DraftCheck>,
  issueDraft: {
    "answer": {
      "atcud": "ABCD1234-7",
      "cancellation": null,
      "cash_vat": false,
      "corrects": null,
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "date": "2026-12-28",
      "document_number": "FT FORMACAO/7",
      "id": "01980000-0000-7000-a000-000000000001",
      "kind": "FT",
      "lines": [
        {
          "amounts": {
            "corrected_vat": null,
            "net": "450.00"
          },
          "corrects_line": null,
          "description": "Hora de consultoria",
          "discount_percent": "0",
          "exemption_code": null,
          "exemption_mention": null,
          "product_code": "HORA",
          "product_id": "01980000-0000-7000-c000-000000000001",
          "quantity": "10",
          "tax_point_date": "2026-12-28",
          "tax_region": "PT",
          "unit": "h",
          "unit_price": "45.00",
          "units_returned": null,
          "vat_category": "NOR",
          "vat_correction": null,
          "vat_percent": "23"
        },
        {
          "amounts": {
            "corrected_vat": null,
            "net": "35.83"
          },
          "corrects_line": null,
          "description": "Livro técnico, 2.ª edição",
          "discount_percent": "10",
          "exemption_code": null,
          "exemption_mention": null,
          "product_code": "LIVRO",
          "product_id": "01980000-0000-7000-c000-000000000002",
          "quantity": "2",
          "tax_point_date": "2026-12-20",
          "tax_region": "PT",
          "unit": "un",
          "unit_price": "19.905",
          "units_returned": null,
          "vat_category": "RED",
          "vat_correction": null,
          "vat_percent": "6"
        }
      ],
      "original_printed": false,
      "outstanding": "591.48",
      "outstanding_in_debit_notes": "0.00",
      "payments": [],
      "replaced_by": null,
      "replaces": null,
      "series_id": "01980000-0000-7000-9000-000000000001",
      "system_entry_date": "2026-12-28T10:15:30",
      "to_return": "0.00",
      "totals": {
        "gross": "591.48",
        "lines_add_up": true,
        "net": "485.829",
        "settled": null,
        "taxes": [
          {
            "base": "35.829",
            "tax_region": "PT",
            "vat": "2.14974",
            "vat_category": "RED",
            "vat_percent": "6"
          },
          {
            "base": "450.00",
            "tax_region": "PT",
            "vat": "103.50",
            "vat_category": "NOR",
            "vat_percent": "23"
          }
        ],
        "totals_add_up": true,
        "vat": "105.64974"
      },
      "training": true,
      "user_code": "ana",
      "waives_withholding": false,
      "withheld": null,
      "withholdings": []
    },
    "body": {
      "confirmed": [
        "clock_behind"
      ],
      "fingerprint": "5f1d7a84db00d2fce00b31a7fc73224f1d5f0a0d4c1b8e6f3a9c2b7d8e4f6a10"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/drafts/01980000-0000-7000-a000-000000000001/issue",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.IssueDraft, T.Document>,
  listDocuments: {
    "answer": {
      "items": [
        {
          "corrects": {
            "document_number": "FT FORMACAO/6",
            "id": "01980000-0000-7000-a000-000000000009"
          },
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "NC FORMACAO/1",
          "email": {
            "at": 1798475000,
            "needs_someone": true,
            "step": "refused"
          },
          "gross": "55.35",
          "id": "01980000-0000-7000-a000-000000000002",
          "is_cancelled": false,
          "is_credited": false,
          "kind": "NC",
          "net": "45.00",
          "outstanding": null,
          "saved_at": 1798453900,
          "series_id": "01980000-0000-7000-9000-000000000002",
          "to_return": null,
          "vat": "10.35"
        },
        {
          "corrects": null,
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "FT FORMACAO/7",
          "email": {
            "at": null,
            "needs_someone": false,
            "step": "to_send"
          },
          "gross": "591.48",
          "id": "01980000-0000-7000-a000-000000000001",
          "is_cancelled": false,
          "is_credited": false,
          "kind": "FT",
          "net": "485.829",
          "outstanding": "591.48",
          "saved_at": 1798452900,
          "series_id": "01980000-0000-7000-9000-000000000001",
          "to_return": "0.00",
          "vat": "105.64974"
        },
        {
          "corrects": null,
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "FT FORMACAO/6",
          "email": {
            "at": 1798453022,
            "needs_someone": false,
            "step": "accepted"
          },
          "gross": "591.48",
          "id": "01980000-0000-7000-a000-000000000009",
          "is_cancelled": false,
          "is_credited": true,
          "kind": "FT",
          "net": "485.829",
          "outstanding": "0.00",
          "saved_at": 1798451900,
          "series_id": "01980000-0000-7000-9000-000000000001",
          "to_return": "55.35",
          "vat": "105.64974"
        }
      ],
      "next": "eyJhIjoxfQ"
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents",
    "query": {
      "after": null,
      "customer_id": "01980000-0000-7000-b000-000000000001",
      "limit": 20
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.ListDocuments, null, T.Page<T.DocumentSummary>>,
  getDocument: {
    "answer": {
      "atcud": "EFGH5678-1",
      "cancellation": null,
      "cash_vat": false,
      "corrects": {
        "document_number": "FT FORMACAO/6",
        "id": "01980000-0000-7000-a000-000000000009",
        "reason": "Hora que não foi feita"
      },
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "date": "2026-12-28",
      "document_number": "NC FORMACAO/1",
      "id": "01980000-0000-7000-a000-000000000002",
      "kind": "NC",
      "lines": [
        {
          "amounts": {
            "corrected_vat": null,
            "net": "45.00"
          },
          "corrects_line": 1,
          "description": "Hora de consultoria",
          "discount_percent": "0",
          "exemption_code": null,
          "exemption_mention": null,
          "product_code": "HORA",
          "product_id": "01980000-0000-7000-c000-000000000001",
          "quantity": "1",
          "tax_point_date": "2026-12-28",
          "tax_region": "PT",
          "unit": "h",
          "unit_price": "45.00",
          "units_returned": true,
          "vat_category": "NOR",
          "vat_correction": null,
          "vat_percent": "23"
        }
      ],
      "original_printed": true,
      "outstanding": null,
      "outstanding_in_debit_notes": null,
      "payments": [],
      "replaced_by": null,
      "replaces": null,
      "series_id": "01980000-0000-7000-9000-000000000002",
      "system_entry_date": "2026-12-28T10:15:30",
      "to_return": null,
      "totals": {
        "gross": "55.35",
        "lines_add_up": true,
        "net": "45.00",
        "settled": null,
        "taxes": [
          {
            "base": "45.00",
            "tax_region": "PT",
            "vat": "10.35",
            "vat_category": "NOR",
            "vat_percent": "23"
          }
        ],
        "totals_add_up": true,
        "vat": "10.35"
      },
      "training": true,
      "user_code": "ana",
      "waives_withholding": false,
      "withheld": null,
      "withholdings": []
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000002",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Document>,
  getCorrectable: {
    "answer": {
      "cancelled": false,
      "cash_vat": false,
      "credited": false,
      "date": "2026-12-28",
      "document_number": "FT FORMACAO/7",
      "id": "01980000-0000-7000-a000-000000000001",
      "left": [
        {
          "base": "35.829",
          "tax_region": "PT",
          "vat": "2.14974",
          "vat_category": "RED",
          "vat_percent": "6"
        },
        {
          "base": "360.00",
          "tax_region": "PT",
          "vat": "82.80",
          "vat_category": "NOR",
          "vat_percent": "23"
        }
      ],
      "lines": [
        {
          "description": "Hora de consultoria",
          "discount_percent": "0",
          "exemption_code": null,
          "left_of_returned": "0",
          "line_number": 1,
          "quantity": "10",
          "tax_region": "PT",
          "unit": "h",
          "unit_price": "45.00",
          "unit_price_now": "45",
          "units_left": "8",
          "value_left": "360",
          "vat_category": "NOR",
          "vat_percent": "23"
        },
        {
          "description": "Livro técnico, 2.ª edição",
          "discount_percent": "10",
          "exemption_code": null,
          "left_of_returned": "0",
          "line_number": 2,
          "quantity": "2",
          "tax_region": "PT",
          "unit": "un",
          "unit_price": "19.905",
          "unit_price_now": "17.9145",
          "units_left": "2",
          "value_left": "35.829",
          "vat_category": "RED",
          "vat_percent": "6"
        }
      ],
      "notes": [
        {
          "document_number": "NC FORMACAO/2",
          "id": "01980000-0000-7000-a000-000000000008"
        }
      ]
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000001/correctable",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Correctable>,
  checkReplacement: {
    "answer": {
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "date": "2026-12-28",
      "earlier_notes": [],
      "fingerprint": "c3a1e07b5d2948f6b0e4d7a9135c8f2e6b7d0a4c9e1f3852d6a8b0c7e5f41239",
      "invoice": {
        "gross": "221.40",
        "lines_add_up": true,
        "net": "180.00",
        "settled": null,
        "taxes": [
          {
            "base": "180.00",
            "tax_region": "PT",
            "vat": "41.40",
            "vat_category": "NOR",
            "vat_percent": "23"
          }
        ],
        "totals_add_up": true,
        "vat": "41.40"
      },
      "lines": [
        {
          "description": "Hora de consultoria",
          "discount_percent": "0",
          "exemption_code": null,
          "net": "180.00",
          "quantity": "4",
          "tax_point_date": "2026-12-18",
          "tax_region": "PT",
          "unit": "h",
          "unit_price": "45.00",
          "vat_category": "NOR",
          "vat_percent": "23"
        }
      ],
      "note": {
        "gross": "221.40",
        "lines_add_up": true,
        "net": "180.00",
        "settled": null,
        "taxes": [
          {
            "base": "180.00",
            "tax_region": "PT",
            "vat": "41.40",
            "vat_category": "NOR",
            "vat_percent": "23"
          }
        ],
        "totals_add_up": true,
        "vat": "41.40"
      },
      "problems": [],
      "to_confirm": [],
      "warnings": [],
      "wrong_customer": {
        "address": null,
        "city": null,
        "country": null,
        "id": null,
        "name": "Consumidor final",
        "nif": "999999990",
        "postal_code": null
      }
    },
    "body": {
      "customer": {
        "record": "01980000-0000-7000-b000-000000000001"
      },
      "invoice_id": "01980000-0000-7000-a000-00000000000a",
      "note": {
        "new": {
          "id": "01980000-0000-7000-a000-00000000000c",
          "reason": "Faltava o NIF do cliente",
          "series_id": "01980000-0000-7000-9000-000000000002"
        }
      },
      "series_id": "01980000-0000-7000-9000-000000000001",
      "undone_notes": []
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/replacements/01980000-0000-7000-a000-00000000000b/check",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.ReplacementContent, T.ReplacementCheck>,
  issueReplacement: {
    "answer": {
      "id": "01980000-0000-7000-a000-00000000000b",
      "invoice": {
        "atcud": "ABCD1234-8",
        "cancellation": null,
        "cash_vat": false,
        "corrects": null,
        "customer": {
          "address": "Rua Inventada, 1",
          "city": "Lisboa",
          "country": "PT",
          "id": "01980000-0000-7000-b000-000000000001",
          "name": "Cliente de Exemplo, Lda.",
          "nif": "599999993",
          "postal_code": "1000-001"
        },
        "date": "2026-12-28",
        "document_number": "FT FORMACAO/8",
        "id": "01980000-0000-7000-a000-00000000000b",
        "kind": "FT",
        "lines": [
          {
            "amounts": {
              "corrected_vat": null,
              "net": "180.00"
            },
            "corrects_line": null,
            "description": "Hora de consultoria",
            "discount_percent": "0",
            "exemption_code": null,
            "exemption_mention": null,
            "product_code": "HORA",
            "product_id": "01980000-0000-7000-c000-000000000001",
            "quantity": "4",
            "tax_point_date": "2026-12-18",
            "tax_region": "PT",
            "unit": "h",
            "unit_price": "45.00",
            "units_returned": null,
            "vat_category": "NOR",
            "vat_correction": null,
            "vat_percent": "23"
          }
        ],
        "original_printed": false,
        "outstanding": "221.40",
        "outstanding_in_debit_notes": "0.00",
        "payments": [],
        "replaced_by": null,
        "replaces": {
          "date": "2026-12-20",
          "document_number": "FT FORMACAO/4",
          "id": "01980000-0000-7000-a000-00000000000a"
        },
        "series_id": "01980000-0000-7000-9000-000000000001",
        "system_entry_date": "2026-12-28T10:20:41",
        "to_return": "0.00",
        "totals": {
          "gross": "221.40",
          "lines_add_up": true,
          "net": "180.00",
          "settled": null,
          "taxes": [
            {
              "base": "180.00",
              "tax_region": "PT",
              "vat": "41.40",
              "vat_category": "NOR",
              "vat_percent": "23"
            }
          ],
          "totals_add_up": true,
          "vat": "41.40"
        },
        "training": true,
        "user_code": "ana",
        "waives_withholding": false,
        "withheld": null,
        "withholdings": []
      },
      "note": {
        "atcud": "EFGH5678-3",
        "cancellation": null,
        "cash_vat": false,
        "corrects": {
          "document_number": "FT FORMACAO/4",
          "id": "01980000-0000-7000-a000-00000000000a",
          "reason": "Faltava o NIF do cliente"
        },
        "customer": {
          "address": null,
          "city": null,
          "country": null,
          "id": null,
          "name": "Consumidor final",
          "nif": "999999990",
          "postal_code": null
        },
        "date": "2026-12-28",
        "document_number": "NC FORMACAO/3",
        "id": "01980000-0000-7000-a000-00000000000c",
        "kind": "NC",
        "lines": [
          {
            "amounts": {
              "corrected_vat": null,
              "net": "180.00"
            },
            "corrects_line": 1,
            "description": "Hora de consultoria",
            "discount_percent": "0",
            "exemption_code": null,
            "exemption_mention": null,
            "product_code": "HORA",
            "product_id": "01980000-0000-7000-c000-000000000001",
            "quantity": "4",
            "tax_point_date": "2026-12-18",
            "tax_region": "PT",
            "unit": "h",
            "unit_price": "45.00",
            "units_returned": true,
            "vat_category": "NOR",
            "vat_correction": null,
            "vat_percent": "23"
          }
        ],
        "original_printed": false,
        "outstanding": null,
        "outstanding_in_debit_notes": null,
        "payments": [],
        "replaced_by": null,
        "replaces": null,
        "series_id": "01980000-0000-7000-9000-000000000002",
        "system_entry_date": "2026-12-28T10:20:41",
        "to_return": null,
        "totals": {
          "gross": "221.40",
          "lines_add_up": true,
          "net": "180.00",
          "settled": null,
          "taxes": [
            {
              "base": "180.00",
              "tax_region": "PT",
              "vat": "41.40",
              "vat_category": "NOR",
              "vat_percent": "23"
            }
          ],
          "totals_add_up": true,
          "vat": "41.40"
        },
        "training": true,
        "user_code": "ana",
        "waives_withholding": false,
        "withheld": null,
        "withholdings": []
      }
    },
    "body": {
      "confirmed": [],
      "content": {
        "customer": {
          "record": "01980000-0000-7000-b000-000000000001"
        },
        "invoice_id": "01980000-0000-7000-a000-00000000000a",
        "note": {
          "new": {
            "id": "01980000-0000-7000-a000-00000000000c",
            "reason": "Faltava o NIF do cliente",
            "series_id": "01980000-0000-7000-9000-000000000002"
          }
        },
        "series_id": "01980000-0000-7000-9000-000000000001",
        "undone_notes": []
      },
      "fingerprint": "c3a1e07b5d2948f6b0e4d7a9135c8f2e6b7d0a4c9e1f3852d6a8b0c7e5f41239"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/replacements/01980000-0000-7000-a000-00000000000b/issue",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.IssueReplacement, T.IssuedReplacement>,
  cancelDocument: {
    "answer": {
      "reason": "Cliente errado",
      "system_entry_date": "2026-12-28T11:02:11",
      "user_code": "ana"
    },
    "body": {
      "confirmed": [],
      "original_printed": true,
      "original_recovered": true,
      "reason": "Cliente errado"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000001/cancel",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.CancelDocument, T.Cancellation>,
  printDocument: {
    "answer": {
      "file_name": "FT-FORMACAO-7.pdf",
      "is_original": true,
      "pdf": "JVBERi0xLjcKJSVFT0YK"
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000001/pdf",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.PrintedDocument>,
  getDocumentEmails: {
    "answer": {
      "fingerprint": "9f2c000000000000000000000000000000000000000000000000000000000000",
      "may_have_been_sent": false,
      "next": {
        "from": "faturas@alojamento.example",
        "from_name": "Empresa de Exemplo, Lda.",
        "is_new_address": true,
        "is_original": true,
        "is_test": true,
        "reply_to": "geral@empresa.example",
        "revision": 2,
        "subject": "[Teste] Fatura FT FORMACAO/7, de Empresa de Exemplo, Lda.",
        "text": "Bom dia,\n\nIsto é um teste. Não pague nada. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.\n\nEm anexo, a fatura FT FORMACAO/7, de Empresa de Exemplo, Lda., NIF 599999993. Total: 123,00 €, por pagar.\n\nSe tiver alguma dúvida, responda a esta mensagem.\n\nSe não era para si, avise-nos, respondendo, e apague-a.\n",
        "to": "geral@empresa.example"
      },
      "problems": [],
      "sent": [
        {
          "at": 1798452960,
          "erase_from": "2037-01-01",
          "erased": null,
          "id": "01980000-0000-7000-f000-000000000001",
          "is_original": true,
          "marks": [],
          "mistake": null,
          "outcome": "refused",
          "refused": {
            "because": "address",
            "detail": "O servidor de email não aceitou o endereço (código 550 5.1.1)."
          },
          "revision": 2,
          "to": "geral@empresa.example",
          "user_code": "ana"
        }
      ]
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000001/emails",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.DocumentEmails>,
  sendDocument: {
    "answer": {
      "fingerprint": "51ab000000000000000000000000000000000000000000000000000000000000",
      "may_have_been_sent": false,
      "next": {
        "from": "faturas@alojamento.example",
        "from_name": "Empresa de Exemplo, Lda.",
        "is_new_address": false,
        "is_original": false,
        "is_test": true,
        "reply_to": "geral@empresa.example",
        "revision": 2,
        "subject": "[Teste] Fatura FT FORMACAO/7, de Empresa de Exemplo, Lda.",
        "text": "Bom dia,\n\nIsto é um teste. Não pague nada. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.\n\nEm anexo, a fatura FT FORMACAO/7, de Empresa de Exemplo, Lda., NIF 599999993. É uma 2.ª via. Total: 123,00 €, por pagar.\n\nSe tiver alguma dúvida, responda a esta mensagem.\n\nSe não era para si, avise-nos, respondendo, e apague-a.\n",
        "to": "geral@empresa.example"
      },
      "problems": [],
      "sent": [
        {
          "at": 1798452960,
          "erase_from": "2037-01-01",
          "erased": null,
          "id": "01980000-0000-7000-f000-000000000001",
          "is_original": true,
          "marks": [],
          "mistake": null,
          "outcome": "refused",
          "refused": {
            "because": "address",
            "detail": "O servidor de email não aceitou o endereço (código 550 5.1.1)."
          },
          "revision": 2,
          "to": "geral@empresa.example",
          "user_code": "ana"
        },
        {
          "at": 1798453020,
          "erase_from": "2037-01-01",
          "erased": null,
          "id": "01980000-0000-7000-f000-000000000002",
          "is_original": true,
          "marks": [],
          "mistake": null,
          "outcome": "accepted",
          "refused": null,
          "revision": 2,
          "to": "geral@empresa.example",
          "user_code": "ana"
        }
      ]
    },
    "body": {
      "address_confirmed": true,
      "fingerprint": "9f2c000000000000000000000000000000000000000000000000000000000000",
      "id": "01980000-0000-7000-f000-000000000002"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/documents/01980000-0000-7000-a000-000000000001/emails",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.SendByEmail, T.DocumentEmails>,
  markEmailMistake: {
    "answer": {
      "at": 1798453020,
      "erase_from": "2029-12-28",
      "erased": null,
      "id": "01980000-0000-7000-f000-000000000002",
      "is_original": true,
      "marks": [
        {
          "at": 1798456560,
          "is_mistake": true,
          "user_code": "chefe"
        }
      ],
      "mistake": {
        "at": 1798456560,
        "user_code": "chefe"
      },
      "outcome": "accepted",
      "refused": null,
      "revision": 2,
      "to": "geral@empresa.example",
      "user_code": "ana"
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/emails/01980000-0000-7000-f000-000000000002/mistake",
    "query": null,
    "revision": 0,
    "status": 200
  } satisfies Example<null, null, T.SentEmail>,
  takeBackEmailMistake: {
    "answer": {
      "at": 1798453020,
      "erase_from": "2037-01-01",
      "erased": null,
      "id": "01980000-0000-7000-f000-000000000002",
      "is_original": true,
      "marks": [
        {
          "at": 1798456560,
          "is_mistake": true,
          "user_code": "chefe"
        },
        {
          "at": 1798460160,
          "is_mistake": false,
          "user_code": "chefe"
        }
      ],
      "mistake": null,
      "outcome": "accepted",
      "refused": null,
      "revision": 2,
      "to": "geral@empresa.example",
      "user_code": "ana"
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/emails/01980000-0000-7000-f000-000000000002/not-a-mistake",
    "query": null,
    "revision": 1,
    "status": 200
  } satisfies Example<null, null, T.SentEmail>,
  listEmails: {
    "answer": {
      "items": [
        {
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "document_id": "01980000-0000-7000-a000-00000000000b",
          "document_number": "FT FORMACAO/8",
          "is_receipt": false,
          "needs": "customer",
          "sent": {
            "at": 1798453020,
            "erase_from": "2037-01-01",
            "erased": null,
            "id": "01980000-0000-7000-f000-000000000003",
            "is_original": true,
            "marks": [],
            "mistake": null,
            "outcome": "refused",
            "refused": {
              "because": "address",
              "detail": "O servidor de email respondeu 550 5.1.1."
            },
            "revision": 2,
            "to": "geral@empresa.example",
            "user_code": "ana"
          },
          "settled": []
        },
        {
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "document_number": "FT FORMACAO/7",
          "is_receipt": false,
          "needs": "mistake",
          "sent": {
            "at": 1798453020,
            "erase_from": "2029-12-28",
            "erased": null,
            "id": "01980000-0000-7000-f000-000000000002",
            "is_original": true,
            "marks": [
              {
                "at": 1798456560,
                "is_mistake": true,
                "user_code": "chefe"
              }
            ],
            "mistake": {
              "at": 1798456560,
              "user_code": "chefe"
            },
            "outcome": "accepted",
            "refused": null,
            "revision": 2,
            "to": "geral@empresa.example",
            "user_code": "ana"
          },
          "settled": []
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/emails",
    "query": {
      "after": null,
      "customer_id": null,
      "limit": 50
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.ListEmails, null, T.Page<T.ListedEmail>>,
  settleEmail: {
    "answer": null,
    "body": {
      "what": "customer_has_it"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/emails/01980000-0000-7000-f000-000000000003/settled",
    "query": null,
    "revision": null,
    "status": 204
  } satisfies Example<null, T.SettleEmail, null>,
  eraseSentAddress: {
    "answer": {
      "at": 1798453020,
      "erase_from": "2029-12-28",
      "erased": {
        "at": 1798460160,
        "user_code": "chefe"
      },
      "id": "01980000-0000-7000-f000-000000000002",
      "is_original": true,
      "marks": [
        {
          "at": 1798456560,
          "is_mistake": true,
          "user_code": "chefe"
        }
      ],
      "mistake": {
        "at": 1798456560,
        "user_code": "chefe"
      },
      "outcome": "accepted",
      "refused": null,
      "revision": 2,
      "to": null,
      "user_code": "ana"
    },
    "body": {
      "before_the_day": true
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/emails/01980000-0000-7000-f000-000000000002/erase",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.EraseSentAddress, T.SentEmail>,
  exportSaft: {
    "answer": {
      "file_name": "TESTE-SAFT-599999993-2026-11.xml"
    },
    "body": {
      "month": 11,
      "year": 2026
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/saft",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.ExportSaft, T.ExportedFile>,
  checkReceipt: {
    "answer": {
      "date": "2026-12-28",
      "fingerprint": "6b1f0c0de2a94d7c8f35a1b26e7094d3c5a8e1f70b924d6385c7e0a91f2b3d46",
      "lines": [
        {
          "document_id": "01980000-0000-7000-a000-000000000005",
          "outstanding_after": "23.00",
          "settled": "100.00"
        },
        {
          "document_id": "01980000-0000-7000-a000-000000000001",
          "outstanding_after": "0.00",
          "settled": "591.48"
        }
      ],
      "problems": [],
      "to_confirm": [
        "clock_behind",
        "repeated_receipt"
      ],
      "totals": {
        "received": "579.74",
        "total": "691.48",
        "withheld": "111.74"
      },
      "warnings": [
        {
          "code": "clock_behind",
          "detail": "O relógio do servidor está atrasado em relação ao último documento. Confirme que a hora está certa antes de continuar.",
          "field": null,
          "line": null,
          "pointer": "",
          "value": null
        },
        {
          "code": "repeated_receipt",
          "detail": "Já há um recibo deste documento com o mesmo valor e a mesma data. Confirme que não é o mesmo dinheiro antes de passar outro.",
          "field": "document_id",
          "line": 1,
          "pointer": "/lines/0/document_id",
          "value": null
        }
      ]
    },
    "body": {
      "confirmed": [],
      "date": null,
      "lines": [
        {
          "document_id": "01980000-0000-7000-a000-000000000005",
          "received": "100.00"
        },
        {
          "document_id": "01980000-0000-7000-a000-000000000001",
          "received": "479.74"
        }
      ],
      "payments": [
        {
          "amount": "500.00",
          "date": "2026-12-27",
          "mechanism": "TB"
        },
        {
          "amount": "79.74",
          "date": "2026-12-28",
          "mechanism": "NU"
        }
      ],
      "seen": null,
      "series_id": "01980000-0000-7000-9000-000000000003",
      "waives_withholding": false,
      "withholdings": [
        {
          "amount": "111.74",
          "description": "Artigo 101.º, n.º 1, alínea b), do Código do IRS",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "kind": "IRS"
        }
      ]
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000001/check",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.ReceiptContent, T.ReceiptCheck>,
  issueReceipt: {
    "answer": {
      "atcud": "JKLM9012-3",
      "cancellation": null,
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "date": "2026-12-28",
      "document_number": "RG FORMACAO/3",
      "id": "01980000-0000-7000-e000-000000000001",
      "lines": [
        {
          "amount": "100.00",
          "document_date": "2026-12-22",
          "document_id": "01980000-0000-7000-a000-000000000005",
          "document_number": "ND FORMACAO/1",
          "kind": "ND"
        },
        {
          "amount": "591.48",
          "document_date": "2026-12-28",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "document_number": "FT FORMACAO/7",
          "kind": "FT"
        }
      ],
      "original_printed": false,
      "payments": [
        {
          "amount": "500.00",
          "date": "2026-12-27",
          "mechanism": "TB"
        },
        {
          "amount": "79.74",
          "date": "2026-12-28",
          "mechanism": "NU"
        }
      ],
      "series_id": "01980000-0000-7000-9000-000000000003",
      "system_entry_date": "2026-12-28T16:20:05",
      "totals": {
        "received": "579.74",
        "total": "691.48",
        "withheld": "111.74"
      },
      "training": true,
      "user_code": "ana",
      "waives_withholding": false,
      "withholdings": [
        {
          "amount": "111.74",
          "description": "Artigo 101.º, n.º 1, alínea b), do Código do IRS",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "kind": "IRS"
        }
      ]
    },
    "body": {
      "confirmed": [
        "clock_behind",
        "repeated_receipt"
      ],
      "date": "2026-12-28",
      "lines": [
        {
          "document_id": "01980000-0000-7000-a000-000000000005",
          "received": "100.00"
        },
        {
          "document_id": "01980000-0000-7000-a000-000000000001",
          "received": "479.74"
        }
      ],
      "payments": [
        {
          "amount": "500.00",
          "date": "2026-12-27",
          "mechanism": "TB"
        },
        {
          "amount": "79.74",
          "date": "2026-12-28",
          "mechanism": "NU"
        }
      ],
      "seen": "6b1f0c0de2a94d7c8f35a1b26e7094d3c5a8e1f70b924d6385c7e0a91f2b3d46",
      "series_id": "01980000-0000-7000-9000-000000000003",
      "waives_withholding": false,
      "withholdings": [
        {
          "amount": "111.74",
          "description": "Artigo 101.º, n.º 1, alínea b), do Código do IRS",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "kind": "IRS"
        }
      ]
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000001/issue",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.ReceiptContent, T.Receipt>,
  listReceipts: {
    "answer": {
      "items": [
        {
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "RG FORMACAO/3",
          "email": {
            "at": 1798474900,
            "needs_someone": false,
            "step": "accepted"
          },
          "id": "01980000-0000-7000-e000-000000000001",
          "is_cancelled": false,
          "of_document": "591.48",
          "saved_at": 1798474805,
          "series_id": "01980000-0000-7000-9000-000000000003",
          "totals": {
            "received": "579.74",
            "total": "691.48",
            "withheld": "111.74"
          }
        },
        {
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "RG FORMACAO/2",
          "email": null,
          "id": "01980000-0000-7000-e000-000000000002",
          "is_cancelled": true,
          "of_document": "591.48",
          "saved_at": 1798473000,
          "series_id": "01980000-0000-7000-9000-000000000003",
          "totals": {
            "received": "591.48",
            "total": "591.48",
            "withheld": "0.00"
          }
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts",
    "query": {
      "after": null,
      "customer_id": null,
      "document_id": "01980000-0000-7000-a000-000000000001",
      "limit": 20
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.ListReceipts, null, T.Page<T.ReceiptSummary>>,
  getReceipt: {
    "answer": {
      "atcud": "JKLM9012-2",
      "cancellation": {
        "reason": "Passado ao cliente errado",
        "system_entry_date": "2026-12-28T16:02:11",
        "user_code": "ana"
      },
      "customer": {
        "address": "Rua Inventada, 1",
        "city": "Lisboa",
        "country": "PT",
        "id": "01980000-0000-7000-b000-000000000001",
        "name": "Cliente de Exemplo, Lda.",
        "nif": "599999993",
        "postal_code": "1000-001"
      },
      "date": "2026-12-28",
      "document_number": "RG FORMACAO/2",
      "id": "01980000-0000-7000-e000-000000000002",
      "lines": [
        {
          "amount": "591.48",
          "document_date": "2026-12-28",
          "document_id": "01980000-0000-7000-a000-000000000001",
          "document_number": "FT FORMACAO/7",
          "kind": "FT"
        }
      ],
      "original_printed": true,
      "payments": [
        {
          "amount": "591.48",
          "date": "2026-12-28",
          "mechanism": "TB"
        }
      ],
      "series_id": "01980000-0000-7000-9000-000000000003",
      "system_entry_date": "2026-12-28T15:50:00",
      "totals": {
        "received": "591.48",
        "total": "591.48",
        "withheld": "0.00"
      },
      "training": true,
      "user_code": "ana",
      "waives_withholding": true,
      "withholdings": []
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000002",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.Receipt>,
  printReceipt: {
    "answer": {
      "file_name": "RG-FORMACAO-3.pdf",
      "is_original": true,
      "pdf": "JVBERi0xLjcKJSVFT0YK"
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000001/pdf",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.PrintedDocument>,
  getReceiptEmails: {
    "answer": {
      "fingerprint": "9f2c000000000000000000000000000000000000000000000000000000000000",
      "may_have_been_sent": false,
      "next": null,
      "problems": [
        {
          "code": "customer_not_asked",
          "detail": "Falta perguntar ao cliente se aceita receber documentos por email. Escreva a resposta na ficha.",
          "field": null,
          "line": null,
          "pointer": "",
          "value": null
        }
      ],
      "sent": []
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000002/emails",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, null, T.DocumentEmails>,
  sendReceipt: {
    "answer": {
      "fingerprint": "51ab000000000000000000000000000000000000000000000000000000000000",
      "may_have_been_sent": false,
      "next": {
        "from": "faturas@alojamento.example",
        "from_name": "Empresa de Exemplo, Lda.",
        "is_new_address": false,
        "is_original": false,
        "is_test": true,
        "reply_to": "geral@empresa.example",
        "revision": 2,
        "subject": "[Teste] Recibo RG FORMACAO/2, de Empresa de Exemplo, Lda.",
        "text": "Bom dia,\n\nIsto é um teste. Não pague nada. O documento em anexo é de formação e não tem valor, e o cliente não recebeu nada.\n\nEm anexo, o recibo RG FORMACAO/2, de Empresa de Exemplo, Lda., NIF 599999993. É uma 2.ª via. Recebemos 123,00 €.\n\nSe tiver alguma dúvida, responda a esta mensagem.\n\nSe não era para si, avise-nos, respondendo, e apague-a.\n",
        "to": "geral@empresa.example"
      },
      "problems": [],
      "sent": [
        {
          "at": 1798452960,
          "erase_from": "2037-01-01",
          "erased": null,
          "id": "01980000-0000-7000-f000-000000000003",
          "is_original": true,
          "marks": [],
          "mistake": null,
          "outcome": "unknown",
          "refused": null,
          "revision": 2,
          "to": "geral@empresa.example",
          "user_code": "ana"
        }
      ]
    },
    "body": {
      "address_confirmed": false,
      "fingerprint": "9f2c000000000000000000000000000000000000000000000000000000000000",
      "id": "01980000-0000-7000-f000-000000000003"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000002/emails",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.SendByEmail, T.DocumentEmails>,
  cancelReceipt: {
    "answer": {
      "reason": "Passado ao cliente errado",
      "system_entry_date": "2026-12-29T09:02:11",
      "user_code": "ana"
    },
    "body": {
      "confirmed": [],
      "original_printed": true,
      "original_recovered": true,
      "reason": "Passado ao cliente errado"
    },
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/receipts/01980000-0000-7000-e000-000000000001/cancel",
    "query": null,
    "revision": null,
    "status": 200
  } satisfies Example<null, T.CancelDocument, T.Cancellation>,
  listOutstanding: {
    "answer": {
      "items": [
        {
          "cash_vat": false,
          "corrects": {
            "document_number": "FT FORMACAO/6",
            "id": "01980000-0000-7000-a000-000000000009"
          },
          "credited": "0.00",
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-22",
          "document_number": "ND FORMACAO/1",
          "id": "01980000-0000-7000-a000-000000000005",
          "kind": "ND",
          "outstanding": "123.00",
          "settled": "0.00",
          "to_return": "0.00",
          "total": "123.00"
        },
        {
          "cash_vat": false,
          "corrects": null,
          "credited": "0.00",
          "customer_id": "01980000-0000-7000-b000-000000000001",
          "customer_name": "Cliente de Exemplo, Lda.",
          "customer_nif": "599999993",
          "date": "2026-12-28",
          "document_number": "FT FORMACAO/7",
          "id": "01980000-0000-7000-a000-000000000001",
          "kind": "FT",
          "outstanding": "591.48",
          "settled": "0.00",
          "to_return": "0.00",
          "total": "591.48"
        }
      ],
      "next": null
    },
    "body": null,
    "path": "/app/companies/01980000-0000-7000-8000-000000000001/outstanding",
    "query": {
      "after": null,
      "customer_id": "01980000-0000-7000-b000-000000000001",
      "filter": null,
      "limit": null
    },
    "revision": null,
    "status": 200
  } satisfies Example<T.ListOutstanding, null, T.Page<T.OutstandingDocument>>,
}

/** One of each problem. */
export const problems: Record<T.Code, T.Problem> = {
  invalid_request: {
    "code": "invalid_request",
    "detail": "Esta página está desatualizada. Copie o que escreveu e recarregue-a.",
    "errors": [
      {
        "code": "invalid",
        "detail": "O valor não é válido.",
        "field": "quantity",
        "line": 1,
        "pointer": "/lines/0/quantity",
        "value": null
      }
    ],
    "retry_after": null,
    "status": 400,
    "support_id": null,
    "to_confirm": []
  },
  signed_out: {
    "code": "signed_out",
    "detail": "A sessão terminou. Entre outra vez.",
    "errors": [],
    "retry_after": null,
    "status": 401,
    "support_id": null,
    "to_confirm": []
  },
  other_entry: {
    "code": "other_entry",
    "detail": "Entretanto, alguém entrou outra vez neste browser. Isto não foi feito. Veja com que nome está antes de continuar.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  wrong_credentials: {
    "code": "wrong_credentials",
    "detail": "O nome ou a palavra-passe não estão certos. Se escreveu o NIF da empresa, confirme-o também.",
    "errors": [],
    "retry_after": null,
    "status": 401,
    "support_id": null,
    "to_confirm": []
  },
  wrong_password: {
    "code": "wrong_password",
    "detail": "A palavra-passe atual não está certa.",
    "errors": [],
    "retry_after": null,
    "status": 403,
    "support_id": null,
    "to_confirm": []
  },
  must_change_password: {
    "code": "must_change_password",
    "detail": "Antes de continuar, tem de mudar a palavra-passe.",
    "errors": [],
    "retry_after": null,
    "status": 403,
    "support_id": null,
    "to_confirm": []
  },
  not_allowed: {
    "code": "not_allowed",
    "detail": "Não tem permissão para isto. Peça a um administrador da empresa.",
    "errors": [],
    "retry_after": null,
    "status": 403,
    "support_id": null,
    "to_confirm": []
  },
  other_site: {
    "code": "other_site",
    "detail": "O pedido veio de outro endereço. Abra o programa no endereço habitual e tente outra vez.",
    "errors": [],
    "retry_after": null,
    "status": 403,
    "support_id": null,
    "to_confirm": []
  },
  not_found: {
    "code": "not_found",
    "detail": "Não existe, ou já não tem acesso.",
    "errors": [],
    "retry_after": null,
    "status": 404,
    "support_id": null,
    "to_confirm": []
  },
  draft_changed: {
    "code": "draft_changed",
    "detail": "Alguma coisa mudou desde que reviu este rascunho: o que lá está, uma ficha ou o dia da fatura. Reveja-o antes de emitir.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  needs_confirmation: {
    "code": "needs_confirmation",
    "detail": "É preciso confirmar os avisos antes de continuar.",
    "errors": [
      {
        "code": "clock_behind",
        "detail": "O relógio do servidor está atrasado em relação ao último documento. Confirme que a hora está certa antes de continuar.",
        "field": null,
        "line": null,
        "pointer": "",
        "value": null
      },
      {
        "code": "unusual_vat_rate",
        "detail": "Confirme a região, o tipo de IVA e a taxa desta linha. Nesta região, a taxa que escreveu é a intermédia.",
        "field": "vat_category",
        "line": 2,
        "pointer": "/lines/1/vat_category",
        "value": "INT"
      }
    ],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": [
      "clock_behind",
      "unusual_vat_rate"
    ]
  },
  series_closed: {
    "code": "series_closed",
    "detail": "A série está fechada. Escolha outra.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  series_before_certificate: {
    "code": "series_before_certificate",
    "detail": "Esta série é de antes do certificado. Peça outra a quem gere o programa.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  company_stopped: {
    "code": "company_stopped",
    "detail": "Não se pode emitir nem exportar o SAF-T, porque um documento já emitido foi alterado. Avise quem gere o programa: é preciso um relatório técnico para continuar. Se tiver de faturar entretanto, use o Portal das Finanças ou impressos de uma tipografia autorizada.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  key_reused: {
    "code": "key_reused",
    "detail": "Não se pode emitir, porque a chave que assina os documentos tem o número de uma antiga. Avise quem gere o programa: uma chave nova precisa de um número novo.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  key_not_proved: {
    "code": "key_not_proved",
    "detail": "Não se pode emitir, porque não há um documento que prove que a chave é a certa. Avise quem gere o programa: pode precisar de uma chave nova, com um número novo.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  no_producer: {
    "code": "no_producer",
    "detail": "Esta versão do programa é só para desenvolver, e não emite documentos nem exporta o SAF-T, porque não diz quem a produz.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  newer_document: {
    "code": "newer_document",
    "detail": "O documento está guardado, mas esta versão do programa não o consegue imprimir. Avise quem gere o programa: é preciso atualizá-lo.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  login_taken: {
    "code": "login_taken",
    "detail": "Esse nome de entrada já existe nesta empresa. Se já trabalhou aqui, use a palavra-passe que tinha. Se não, ou se já não se lembra dela, escolha outro nome.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  user_code_taken: {
    "code": "user_code_taken",
    "detail": "Esse código de utilizador já foi usado nesta empresa. Escolha outro. Se for para alguém que volta, fica com o código que tinha se entrar com o nome e a palavra-passe de antes.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  already_invited: {
    "code": "already_invited",
    "detail": "Já há um convite por aceitar com este código de utilizador, com outro nome ou outro papel. Escolha outro código. Se quer corrigir esse convite, retire-o primeiro.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  invitation_used: {
    "code": "invitation_used",
    "detail": "Este convite já foi aceite. Procure a pessoa na lista e, se não devia ter entrado, retire-a da empresa.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  last_administrator: {
    "code": "last_administrator",
    "detail": "A empresa tem de ficar com um administrador que consiga entrar. Escolha outro primeiro.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  code_for_oneself: {
    "code": "code_for_oneself",
    "detail": "Para mudar a sua palavra-passe, escreva também a atual. Se a esqueceu, peça um código a outro administrador ou a quem gere esta instalação do programa.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  needs_invitation: {
    "code": "needs_invitation",
    "detail": "Esta pessoa nunca escolheu um nome de entrada. Convide-a, com outro código de utilizador.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  already_issued: {
    "code": "already_issued",
    "detail": "Este recibo já foi emitido. Se estiver errado, anule-o antes de passar outro.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  receipt_changed: {
    "code": "receipt_changed",
    "detail": "Alguma coisa mudou nestes documentos desde que reviu o recibo: outro recibo, uma nota ou uma anulação. Nada foi emitido. Veja o que falta receber antes de continuar.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  nothing_to_export: {
    "code": "nothing_to_export",
    "detail": "Não há documentos neste período, por isso não há ficheiro. Se a empresa não passou mesmo nenhuma fatura durante um mês, nem noutro programa, tem de o dizer à AT no Portal das Finanças, no prazo da comunicação mensal.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  year_takes_too_long: {
    "code": "year_takes_too_long",
    "detail": "O ficheiro do ano inteiro demorou demais, e o programa desistiu dele. Em princípio, é por haver muitos documentos. Peça um mês de cada vez: quando é pelo tamanho, a AT aceita um ficheiro por mês. Guarde-os todos, sem os juntar num só.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  already_replaced: {
    "code": "already_replaced",
    "detail": "Já saiu uma fatura no lugar desta. Abra-a antes de continuar.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  replacement_changed: {
    "code": "replacement_changed",
    "detail": "Alguma coisa mudou desde que reviu: a fatura, as notas, a ficha do cliente ou o dia. Nada foi emitido. Reveja antes de continuar.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  email_changed: {
    "code": "email_changed",
    "detail": "Alguma coisa mudou desde que abriu esta mensagem: o documento, o endereço, o texto ou o que já seguiu. Nada foi enviado agora. Veja outra vez antes de enviar.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  series_already_created: {
    "code": "series_already_created",
    "detail": "Esta série já foi criada, com outro tipo ou outro código. Veja as séries da empresa antes de criar outra.",
    "errors": [],
    "retry_after": null,
    "status": 409,
    "support_id": null,
    "to_confirm": []
  },
  draft_deleted: {
    "code": "draft_deleted",
    "detail": "O rascunho foi apagado. Se ainda precisa dele, crie outro.",
    "errors": [],
    "retry_after": null,
    "status": 410,
    "support_id": null,
    "to_confirm": []
  },
  draft_issued: {
    "code": "draft_issued",
    "detail": "O rascunho já foi emitido. Abra o documento.",
    "errors": [],
    "retry_after": null,
    "status": 410,
    "support_id": null,
    "to_confirm": []
  },
  changed_meanwhile: {
    "code": "changed_meanwhile",
    "detail": "Nada se gravou: isto mudou entretanto, noutro separador ou por outra pessoa. Compare as duas versões e tente outra vez.",
    "errors": [],
    "retry_after": null,
    "status": 412,
    "support_id": null,
    "to_confirm": []
  },
  too_large: {
    "code": "too_large",
    "detail": "O pedido é demasiado grande. Divida-o em partes.",
    "errors": [],
    "retry_after": null,
    "status": 413,
    "support_id": null,
    "to_confirm": []
  },
  invalid_draft: {
    "code": "invalid_draft",
    "detail": "O rascunho ainda não pode ser emitido. Corrija os campos assinalados.",
    "errors": [
      {
        "code": "date_before_last",
        "detail": "A série já tem um documento de 2027-01-15. Escolha esse dia ou um posterior, ou outra série.",
        "field": "date",
        "line": null,
        "pointer": "/date",
        "value": "2027-01-15"
      },
      {
        "code": "negative",
        "detail": "Não pode ser negativo.",
        "field": "unit_price",
        "line": 3,
        "pointer": "/lines/2/unit_price",
        "value": null
      },
      {
        "code": "cannot_print",
        "detail": "O PDF não sabe escrever 😀. Retire ou troque esses caracteres.",
        "field": "description",
        "line": 1,
        "pointer": "/lines/0/description",
        "value": "😀"
      }
    ],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  invalid_receipt: {
    "code": "invalid_receipt",
    "detail": "O recibo ainda não pode ser emitido. Corrija os campos assinalados.",
    "errors": [
      {
        "code": "does_not_add_up",
        "detail": "O que recebeu destes documentos soma 579,74 euros, e os pagamentos têm de dar o mesmo. Se recebeu só uma parte, baixe o valor dos documentos. Se recebeu a mais, registe só a parte que paga estes documentos.",
        "field": "payments",
        "line": null,
        "pointer": "/payments",
        "value": "579.74"
      },
      {
        "code": "more_than_outstanding",
        "detail": "Neste documento só falta receber 591,48 euros, já com o que o cliente reteve. Baixe o valor.",
        "field": "received",
        "line": 2,
        "pointer": "/lines/1/received",
        "value": "591.48"
      },
      {
        "code": "repeated_document",
        "detail": "Este documento está repetido. Junte os valores numa só linha.",
        "field": "document_id",
        "line": 3,
        "pointer": "/lines/2/document_id",
        "value": null
      },
      {
        "code": "required",
        "detail": "Falta preencher.",
        "field": "withholdings.description",
        "line": 1,
        "pointer": "/withholdings/0/description",
        "value": null
      }
    ],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  invalid_replacement: {
    "code": "invalid_replacement",
    "detail": "A fatura nova ainda não pode ser emitida, e nada saiu. Corrija os campos assinalados.",
    "errors": [
      {
        "code": "receipts_stay",
        "detail": "Esta fatura já tem recibos, e o programa ainda não sabe passar o que foi pago para a fatura nova. Não anule um recibo do que recebeu, nem credite a fatura sem passar a nova. Fale com o contabilista.",
        "field": "invoice_id",
        "line": null,
        "pointer": "/invoice_id",
        "value": null
      },
      {
        "code": "series_closed",
        "detail": "A série está fechada. Escolha outra.",
        "field": "note.new.series_id",
        "line": null,
        "pointer": "/note/new/series_id",
        "value": null
      },
      {
        "code": "required",
        "detail": "Falta preencher.",
        "field": "customer",
        "line": null,
        "pointer": "/customer",
        "value": null
      }
    ],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  invalid_fields: {
    "code": "invalid_fields",
    "detail": "Há campos por corrigir.",
    "errors": [
      {
        "code": "too_short",
        "detail": "Tem de ter pelo menos 15 caracteres.",
        "field": "password",
        "line": null,
        "pointer": "/password",
        "value": "15"
      },
      {
        "code": "invalid_login",
        "detail": "Use entre 3 e 100 caracteres: letras sem acentos, algarismos e ._@+-.",
        "field": "login",
        "line": null,
        "pointer": "/login",
        "value": null
      }
    ],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  invalid_period: {
    "code": "invalid_period",
    "detail": "Escolha um ano ou um mês que já tenha começado.",
    "errors": [],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  invalid_code: {
    "code": "invalid_code",
    "detail": "O código não existe, já foi usado, passou do prazo ou é de outra empresa. Abra o endereço que veio com ele. Se não der, peça outro a quem lho deu.",
    "errors": [],
    "retry_after": null,
    "status": 422,
    "support_id": null,
    "to_confirm": []
  },
  precondition_required: {
    "code": "precondition_required",
    "detail": "Esta página não disse que versão estava a alterar. Copie o que escreveu e recarregue-a.",
    "errors": [],
    "retry_after": null,
    "status": 428,
    "support_id": null,
    "to_confirm": []
  },
  too_many_attempts: {
    "code": "too_many_attempts",
    "detail": "Demasiadas tentativas. Espere um pouco antes de tentar outra vez.",
    "errors": [],
    "retry_after": 60,
    "status": 429,
    "support_id": null,
    "to_confirm": []
  },
  internal_error: {
    "code": "internal_error",
    "detail": "Algo falhou no servidor, e pode ter ficado feito. Se estava a emitir, repita este mesmo pedido: não crie outro rascunho nem comece outro recibo.",
    "errors": [],
    "retry_after": null,
    "status": 500,
    "support_id": "01980000-0000-7000-d000-000000000001",
    "to_confirm": []
  },
  try_again: {
    "code": "try_again",
    "detail": "O servidor está ocupado, e este pedido não foi feito. Repita-o tal como estava.",
    "errors": [],
    "retry_after": 1,
    "status": 503,
    "support_id": null,
    "to_confirm": []
  },
  company_unavailable: {
    "code": "company_unavailable",
    "detail": "Esta empresa não está disponível, e tentar outra vez não resolve. Copie o que escreveu: pode não estar gravado. Avise quem gere este programa: o motivo está nos registos. Se tiver de faturar entretanto, use o Portal das Finanças ou impressos de uma tipografia autorizada.",
    "errors": [],
    "retry_after": null,
    "status": 503,
    "support_id": null,
    "to_confirm": []
  },
  second_copy_stopped: {
    "code": "second_copy_stopped",
    "detail": "Este pedido não foi feito. Enquanto a cópia noutra máquina estiver parada, nada se grava, para não se perderem documentos. Avise quem gere este programa e, depois, repita-o tal como estava.",
    "errors": [],
    "retry_after": null,
    "status": 503,
    "support_id": null,
    "to_confirm": []
  },
  month_takes_too_long: {
    "code": "month_takes_too_long",
    "detail": "O ficheiro deste mês demorou demais, e o programa desistiu dele. Tente outra vez mais tarde. Se voltar a acontecer, avise quem gere este programa: a empresa pode já ter documentos demais para este servidor.",
    "errors": [],
    "retry_after": null,
    "status": 503,
    "support_id": "01980000-0000-7000-d000-000000000001",
    "to_confirm": []
  },
  signing_unavailable: {
    "code": "signing_unavailable",
    "detail": "Não foi possível assinar o documento. Tente outra vez.",
    "errors": [],
    "retry_after": 5,
    "status": 503,
    "support_id": null,
    "to_confirm": []
  },
}
