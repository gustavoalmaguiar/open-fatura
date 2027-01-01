// SPDX-License-Identifier: AGPL-3.0-or-later
// Every text of the screens, in Portuguese of Portugal. Another language is another file with the same type, and
// nothing else changes. What the server says already comes written in `detail`, and `problems` only has what the
// screens can say better.
import type { Creatable } from '../company/new-series.ts'
import type { AtRisk, Effect } from '../correct/change.ts'
import type { Trade } from '../company/particulars.ts'
import type { Why, WhyNot } from '../route.ts'
import type { Code, CompanyKind, Day, Decimal, FieldProblem, PaymentMechanism, Problem, ProducerOf, Role, SaveDraft, Settled, WithholdingKind } from '../contract/types.ts'
import type { Doubt, LineField } from '../draft/compare.ts'
import type { Field } from '../draft/content.ts'
import type { AskedCode } from '../draft/issuing.ts'
import { isSameAmount } from '../numbers.ts'
import type { Law, WrongWhy } from '../receive/content.ts'
import { formats } from './format.ts'

const f = formats('pt-PT')

/** A price as people read it, and whether it's all of it. */
type Readable = { price: Decimal; isExact: boolean }
const about = ({ price, isExact }: Readable) => `${isExact ? '' : 'cerca de '}${f.price(price)}`

const count = (many: number, one: string, more: string) => `${many} ${many === 1 ? one : more}`
const list = (items: string[]) => new Intl.ListFormat('pt-PT', { type: 'conjunction' }).format(items)

/** Nothing can be saved until someone puts the other machine right, and everything can still be seen. */
const SECOND_COPY = 'Agora não se consegue gravar, porque a cópia de segurança noutra máquina parou. Avise quem gere este programa.'

/** Of the waiver of who earns little (Código do IRS, article 101-B(3)). The one of the expenses has no limit. */
const WAIVER_LIMIT =
  'Por esse limite, quem já lá chegou no ano passado não a pode usar, e quem lá chegar durante este ano deixa de a poder usar no mês seguinte. Nas despesas, o limite não conta.'

/** "Oficina Exemplo, Lda." already ends with one. */
/** As the paper says it. */
const PAID_BY = {
  CC: 'por cartão de crédito', CD: 'por cartão de débito', CH: 'por cheque', CI: 'por crédito documentário internacional', CO: 'por cheque ou cartão oferta',
  CS: 'por compensação de saldos', DE: 'em dinheiro eletrónico', LC: 'por letra comercial', MB: 'por referência Multibanco', NU: 'em numerário', OU: 'por outro meio',
  PR: 'por permuta de bens', TB: 'por transferência bancária ou débito direto', TR: 'em títulos de compensação extrassalarial',
} as const satisfies Record<PaymentMechanism, string>

/** The same in a question. Only the paper has the names of the law. */
const SAID_BY = { ...PAID_BY, NU: 'em dinheiro', OU: 'por MB WAY ou outro meio' } as const satisfies Record<PaymentMechanism, string>

/** Why a company stopped, and where else to issue in the meantime. */
const STOPPED = 'Um documento já emitido foi alterado. Pode consultar os outros. Avise quem gere este programa: é preciso um relatório técnico para continuar.'
const ELSEWHERE = 'o Portal das Finanças ou impressos de uma tipografia autorizada'

const stop = (text: string) => (text.endsWith('.') ? text : `${text}.`)

/** A sentence after a colon. "PDF" and "IVA" stay as they are. */
const inside = (text: string) => (/^\p{Lu}(\p{Ll}|\s)/u.test(text) ? text.charAt(0).toLowerCase() + text.slice(1) : text)

/** Who changed a draft: another tab of the same person, someone, or nobody knows. */
export type Who = { is: 'me' } | { is: 'other'; name: string | null }

const seriesOf = {
  FT: { of: 'faturas', the: 'das faturas' },
  FR: { of: 'faturas-recibo', the: 'das faturas-recibo' },
  NC: { of: 'notas de crédito', the: 'das notas de crédito' },
  ND: { of: 'notas de débito', the: 'das notas de débito' },
  RG: { of: 'recibos', the: 'dos recibos' },
} as const satisfies Record<Creatable, { of: string; the: string }>

const lineFields: Record<LineField | 'discount' | 'exemption' | 'product', string> = {
  description: 'descrição',
  quantity: 'quantidade',
  price: 'preço',
  discount: 'desconto',
  vat: 'IVA',
  exemption: 'motivo da isenção',
  product: 'artigo',
}

const credits = (notes: string[]) => (notes.length === 1 ? `A nota de crédito ${notes[0]} credita-a toda` : `As notas de crédito ${notes.join(' e ')}, juntas, creditam-na toda`)
/** Of the proofs that a note needs. */
const withoutProof = ({ amount }: AtRisk, ofWhat: string) => (amount === null ? `Sem uma delas, pode perder o IVA ${ofWhat}.` : `Sem uma delas, perde os ${f.euros(amount)} de IVA ${ofWhat}.`)
const theNotes = (notes: string[]) => (notes.length === 1 ? `a nota de crédito ${notes[0]}` : `as notas de crédito ${notes.join(' e ')}`)

/** Of a code to send to someone. */
type Letter = { inviter: string; company: string; address: string; everyCompany: string; code: string; until: string; isReader: boolean; isTraining: boolean }
const ONLY_TEST = 'Só para desenvolver, com dados inventados. Os documentos não são faturas.'

const roles: Record<Role, string> = { admin: 'Administrador', member: 'Passa faturas', reader: 'Só consulta' }

const fields: Record<Field, string> = { series_id: 'a série', date: 'a data', customer: 'o cliente', lines: 'as linhas' }

const regions: Record<string, string> = { PT: 'Continente', 'PT-AC': 'Açores', 'PT-MA': 'Madeira' }

const vat = (category: string | null, percent: Decimal | null, region: string) => {
  if (category === 'ISE') return 'Isento'
  if (category === 'NS') return 'Não sujeito'
  if (percent === null) return null
  return region === 'PT' ? f.percent(percent) : `${f.percent(percent)} ${regions[region] ?? region}`
}

export const pt = {
  language: 'pt-PT',
  ...f,
  list,
  region: (code: string) => regions[code] ?? code,
  vat,

  app: 'open-fatura',
  /** In every screen with documents, until the program is certified. */
  test: {
    word: 'Documentos de teste',
    text: 'Só para desenvolver, com dados inventados. Estes documentos não são faturas.',
  },

  common: {
    loading: 'A abrir…',
    retry: 'Tentar outra vez',
    cancel: 'Cancelar',
    chooseOne: 'Escolha uma resposta.',
    working: 'Um momento…',
    back: 'Voltar',
    close: 'Fechar',
    choose: 'Escolher',
    more: 'Mostrar mais',
    reload: 'Recarregar a página',
    copy: 'Copiar',
    copied: 'Copiado',
    signOut: 'Sair',
    haveCode: 'Tenho um código',
    nowhere: 'Esta página não existe',
    nowhereText: 'O endereço pode ter um engano, ou ser de uma página que já mudou.',
    toStart: 'Ir para o início',
  },

  problem: {
    silent: 'O servidor não respondeu. Confirme a ligação à internet e tente outra vez.',
    unavailable: `Esta empresa não abre, e tentar outra vez não resolve. Avise quem gere este programa. Se tiver de faturar entretanto, use ${ELSEWHERE}.`,
    /**
     * When it was only to show something. Nobody asked for anything to be done, and whoever has just issued an invoice would read that
     * it wasn't. Also when the same thing was asked before and got no answer. `null` is what is said anywhere else with that code,
     * which can't speak of it either. A new code doesn't compile until someone chooses.
     */
    reading: {
      try_again: 'O servidor está ocupado. Tente outra vez daqui a pouco.',
      internal_error: 'Algo falhou no servidor. Tente outra vez. Se continuar, fale com quem gere este programa.',
      signed_out: 'A sessão tinha acabado. Já entrou outra vez: tente outra vez.',
      must_change_password: 'Tinha de mudar a palavra-passe. Já a mudou: tente outra vez.',
      other_entry: 'Entretanto, alguém entrou outra vez neste browser. Confirme o seu nome no topo e tente outra vez.',
      signing_unavailable: 'O programa que assina os documentos não respondeu. Tente outra vez.',
      changed_meanwhile: 'Isto mudou entretanto. Tente outra vez.',
      receipt_changed: 'Alguma coisa mudou nestes documentos. Tente outra vez.',
      replacement_changed: 'Alguma coisa mudou nestes documentos. Veja-os outra vez antes de emitir.',
      email_changed: 'Alguma coisa mudou desde que abriu esta mensagem',
      invalid_replacement: 'A fatura nova ainda não pode ser emitida. Corrija os campos assinalados.',
      second_copy_stopped: SECOND_COPY,
      invalid_request: null,
      wrong_credentials: null,
      wrong_password: null,
      not_allowed: null,
      other_site: null,
      not_found: null,
      draft_changed: null,
      needs_confirmation: null,
      series_closed: null,
      series_before_certificate: null,
      company_stopped: null,
      company_unavailable: null,
      key_reused: null,
      key_not_proved: null,
      no_producer: null,
      newer_document: null,
      login_taken: null,
      user_code_taken: null,
      already_invited: null,
      invitation_used: null,
      last_administrator: null,
      code_for_oneself: null,
      needs_invitation: null,
      already_issued: null,
      series_already_created: null,
      already_replaced: null,
      draft_deleted: null,
      draft_issued: null,
      too_large: null,
      invalid_draft: null,
      invalid_receipt: null,
      invalid_fields: null,
      invalid_code: null,
      invalid_period: null,
      nothing_to_export: null,
      year_takes_too_long: null,
      month_takes_too_long: null,
      precondition_required: null,
      too_many_attempts: null,
    } satisfies Record<Code, string | null> as Record<Code, string | null>,
    /** After any of those, when something that was asked before got no answer. */
    before: 'A tentativa anterior ficou sem resposta, e pode ter ficado feita.',
    outdated: 'Esta página está desatualizada. Copie o que escreveu, recarregue-a e procure o que pediu.',
    support: 'Código para quem gere este programa:',
    wait: (seconds: number) =>
      seconds < 90 ? `Pode tentar daqui a ${count(seconds, 'segundo', 'segundos')}.` : `Pode tentar daqui a ${Math.ceil(seconds / 60)} minutos.`,
    inLine: (line: number, what: keyof typeof lineFields | null, text: string) =>
      `Linha ${line}${what === null ? '' : `, ${lineFields[what]}`}: ${inside(text)}`,
    /** When the server only says that something is missing. */
    missing: {
      customer: 'Falta o cliente. Para quem não der o NIF, há o «Consumidor final».',
      lines: 'O documento ainda não tem linhas. Junte a primeira.',
      product: (line: number) => `A linha ${line} não tem artigo. Tire-a e junte-a outra vez.`,
      quantity: (line: number) => `A linha ${line} ainda não tem quantidade.`,
      price: (line: number) => `A linha ${line} ainda não tem preço.`,
      vat: (line: number) => `Escolha o IVA na linha ${line}.`,
      exemption: (line: number) =>
        `Falta dizer porque é que a linha ${line} não leva IVA. O motivo sai na fatura, por lei. Na dúvida, confirme-o com o seu contabilista.`,
    },
    /** The server says to shorten it, and here it only comes out whole. */
    longDiscount: (line: number) =>
      `Linha ${line}, desconto: tem casas decimais a mais para se fazer a conta. Aqui só se consegue tirar o desconto todo, e o total muda.`,
    /** The server doesn't say which day, and that's what helps to decide. */
    futureDate: (day: Day) => `Se emitir assim, a próxima fatura desta série não pode ter data anterior a ${f.day(day)}.`,
    number: {
      not_a_number: 'Não percebemos este número. Um exemplo: 12,50.',
      too_many_places: 'Tem casas decimais a mais.',
      too_big: 'Não cabe aqui um número tão grande.',
    },
    date: 'Não percebemos esta data. Um exemplo: 27/01/2027.',
  },

  /** docs/contrato.md, "Com quem falar". It's of the whole installation, and not of the company. */
  contact: {
    is: 'Quem gere este programa:',
    /** Only when nobody wrote one. If it couldn't be read, nobody knows. */
    none: 'Se não sabe quem é, pergunte a quem lhe deu acesso.',
  },

  /** Instead of the text of the server, where the screen knows more. */
  problems: {
    internal_error: () => 'Algo falhou no servidor, e não sabemos se ficou feito. Tente outra vez. Se continuar, fale com quem gere este programa.',
    draft_changed: () => 'O rascunho, uma ficha ou o dia do documento mudou desde que o reviu. Está aqui como ficou: reveja-o outra vez antes de emitir.',
    signed_out: () => 'A sessão tinha acabado, e este pedido não foi feito. Já entrou outra vez: repita-o.',
    must_change_password: () => 'Tinha de mudar a palavra-passe, e este pedido não foi feito. Já a mudou: repita-o.',
    other_entry: () => 'Entretanto, alguém entrou outra vez neste browser, e este pedido não foi feito. Confirme o seu nome no topo e repita-o.',
    signing_unavailable: () => 'Não foi possível assinar o documento, e nada foi emitido. O rascunho está gravado. Tente outra vez e, se continuar, fale com quem gere este programa.',
    not_allowed: () => 'O seu acesso não permite isto. Peça a um administrador da empresa.',
    second_copy_stopped: () => SECOND_COPY,
  } satisfies Partial<Record<Code, (problem: Problem) => string>> as Partial<Record<Code, (problem: Problem) => string>>,

  signIn: {
    title: 'Entrar',
    nif: 'NIF da empresa',
    nifHint: 'O número de contribuinte da empresa, com 9 algarismos. O seu NIF, se trabalha por conta própria.',
    login: 'Nome de entrada',
    password: 'Palavra-passe',
    show: 'Mostrar',
    hide: 'Esconder',
    submit: 'Entrar',
    working: 'A entrar…',
    forgot:
      'Esqueceu-se da palavra-passe? Peça um código a um administrador da sua empresa. Se não houver outro, fale com quem gere este programa.',
    ended: 'A sua sessão acabou',
    endedText: 'O que escreveu continua aqui. Entre outra vez para continuar.',
    notMe: (login: string) => `Não é ${login}?`,
    leave: 'Entrar com outro nome',
    leaveWarning: 'O que ainda não estava gravado perde-se.',
    wrongWithNif:
      'Não foi possível entrar. Confirme o NIF, o nome e a palavra-passe. Depois de várias tentativas é preciso esperar alguns minutos, mesmo com tudo certo. Se continuar, a empresa pode estar indisponível: avise quem gere este programa.',
    /** The password can be right. */
    unsure: 'O programa não conseguiu conferir o nome e a palavra-passe. Tente outra vez daqui a pouco, sem mudar nada.',
    codeElsewhere: 'Se lhe deram um código, abra o endereço que veio com ele.',
    missing: { nif: 'Escreva o NIF da empresa.', login: 'Escreva o seu nome de entrada.', password: 'Escreva a palavra-passe.' },
    notKept:
      'O nome e a palavra-passe estão certos, mas o browser não guardou a sessão. Num endereço sem HTTPS, use o Chrome, o Edge ou o Firefox. Se o problema continuar, fale com quem gere este programa.',
    /** Another tab of this browser has another session. */
    changed: {
      same: 'Entrou outra vez neste browser',
      sameText: (now: string) => `Foi noutro separador, e está como ${now}. O que escreveu nesta página continua aqui.`,
      other: 'Entrou outra pessoa neste browser',
      otherText: (before: string, now: string) =>
        `Esta página estava com ${before}, e o browser está agora com ${now}. O que ${before} fez aqui não se mostra, e nada se grava nem se emite com o nome errado.`,
      loses: (before: string, now: string) => `Há alterações de ${before} por gravar. Perdem-se, com o que tiver a meio, se continuar como ${now}.`,
      mayLose: (before: string, now: string) => `O que ${before} tiver a meio, como uma ficha de cliente, perde-se se continuar como ${now}.`,
      goOn: (now: string) => `Continuar como ${now}`,
      signIn: (before: string) => `Entrar como ${before}`,
    },
    silent: 'Não conseguimos saber se já entrou',
  },

  code: {
    title: 'Tenho um código',
    text: 'O código vem de um administrador da empresa ou de quem gere este programa, e serve uma só vez.',
    label: 'Código',
    next: 'Continuar',
    missing: 'Escreva o código que lhe deram.',
    invitation: (company: string) => `Convite para ${company}`,
    invitationFor: (name: string) => `Este convite é para ${name}. Se não é esta pessoa, não o use.`,
    login: 'Invente um nome de entrada',
    loginHint: 'Letras sem acentos, algarismos e . _ @ + -',
    password: 'Invente uma palavra-passe',
    passwordHint: '15 caracteres ou mais. Quatro palavras ao acaso são uma boa escolha.',
    join: 'Criar o acesso e entrar',
    comesBack: 'Se já trabalhou nesta empresa, use o nome e a palavra-passe que tinha.',
    signInInstead: 'Já tenho acesso: entrar',
    wasChanged: 'A palavra-passe mudou. Falta só usar o código, que ainda está aqui.',
    unsure: 'O programa não conseguiu conferir o código. Tente outra vez daqui a pouco.',
    /** The code works once, and with the same ones the page signs in if it already did. */
    mayBeUsed: (isInvitation: boolean) => `O servidor está ocupado. O código pode já ter servido. Tente outra vez daqui a pouco, com ${isInvitation ? 'o mesmo nome e ' : ''}a mesma palavra-passe.`,
    recovery: 'Escolha outra palavra-passe',
    recoveryText: (login: string) => `O seu nome de entrada é ${login}. Ao mudar a palavra-passe, as outras sessões acabam.`,
    recover: 'Mudar e entrar',
    working: 'Um momento…',
    silent: (isInvitation: boolean) => `O servidor não respondeu, e não conseguimos entrar com o que escolheu. O código pode já ter servido. Tente outra vez, com ${isInvitation ? 'o mesmo nome e ' : ''}a mesma palavra-passe.`,
    signIn: 'Ficou feito. Entre agora com o que escolheu.',
  },

  password: {
    title: 'Escolha outra palavra-passe',
    text: 'Um administrador pediu que a mudasse. Só depois pode continuar.',
    onlyHere: 'Muda só nesta empresa. Se entra noutras, a palavra-passe delas fica como está.',
    current: 'Palavra-passe atual',
    new: 'Palavra-passe nova',
    submit: 'Mudar a palavra-passe',
    working: 'A mudar…',
    after: {
      silent: 'O servidor não respondeu, e não sabemos se a palavra-passe mudou. Tente outra vez. Se a atual já não servir, entre com a nova.',
      unchanged: 'O servidor não respondeu, e a palavra-passe continua a ser a antiga. Tente outra vez.',
      sign_in: 'O servidor não respondeu a tempo. Entre com a palavra-passe nova ou, se não der, com a antiga.',
    },
    missing: 'Falta preencher.',
  },

  companies: {
    title: 'Escolher a empresa',
    nif: (nif: string) => `NIF ${nif}`,
    /** Two companies can have the same name, and two people can be in the same browser. */
    as: (nif: string, login: string, role: Role | null) => `NIF ${nif} · ${login} · ${role === null ? 'Tem de mudar a palavra-passe' : roles[role]}`,
    another: 'Entrar noutra empresa',
    leaveAll: 'Sair de todas',
    unanswered: (names: (string | null)[]) => {
      const known = names.filter((it) => it !== null)
      if (names.length === 1) return `${known[0] ?? 'Uma das suas empresas'} não respondeu`
      return known.length === names.length ? `${f.list(known)} não responderam` : `${names.length} das suas empresas não responderam`
    },
    stillOpen: (names: string[]) => `Ainda há sessão aberta em ${f.list(names)}`,
    stillOpenText: 'Cada empresa tem a sua entrada, e sair de uma não fecha as outras. Se este computador não é só seu, saia de todas.',
    mayBeOpen: 'Não conseguimos confirmar se há outra empresa aberta neste browser',
    mayBeOpenText: 'Se este computador não é só seu, saia de todas. Se não der, feche o browser.',
    unansweredText: 'Não sabemos se a sua sessão ainda está aberta aí. As outras empresas funcionam.',
    stillIn: (names: (string | null)[]) => {
      const known = names.filter((it) => it !== null)
      return `Não conseguimos sair de ${known.length === names.length ? f.list(known) : names.length === 1 ? 'uma empresa' : `${names.length} empresas`}`
    },
    stillInText: 'A sessão continua aberta neste browser. Se este computador não for seu, feche o browser. Se for, tente sair outra vez mais tarde.',
    gone: (company: string | null) => `Já não tem acesso a ${company ?? 'esta empresa'}`,
    goneText: 'Um administrador retirou-lhe o acesso. Se foi engano, peça-lhe um convite novo.',
    stuck: (company: string | null) => `Falta gravar o que escreveu${company === null ? '' : ` em ${company}`}`,
    unsure: {
      invoice: (company: string | null) => `Não sabemos se uma fatura foi emitida${company === null ? '' : ` em ${company}`}`,
      other: (company: string | null) => `Há um pedido sem resposta${company === null ? '' : ` em ${company}`}`,
    },
    unsureText: {
      invoice: 'Pediu para a emitir e mudou de página antes da resposta. Pode ter sido emitida. Abra o rascunho dela para ver, e não faça outra antes disso.',
      other: 'Pediu para anular um documento, ou para emitir uma nota ou um recibo, e mudou de página antes da resposta. Abra a fatura ou o recibo para ver o que aconteceu, antes de fazer outra coisa.',
    },
    seeUnsure: 'Ver os rascunhos e documentos',
    stuckText: {
      waiting: 'Continuamos a tentar enquanto esta página estiver aberta. Se a fechar agora, perde-se.',
      person: 'Precisa de uma decisão sua: abra o rascunho para ver porquê. Se fechar esta página agora, perde-se.',
      away: 'Tem de entrar outra vez nessa empresa. Se fechar esta página agora, perde-se.',
    },
    seeStuck: 'Ver o que falta gravar',
    notSaved: 'Isto não se gravou. Copie-o, se ainda lhe fizer falta: ao fechar esta página, perde-se.',
  },

  account: {
    label: (login: string) => `A sua conta: ${login}`,
    change: 'Escolher outra empresa',
    source: 'Código-fonte deste programa',
    unsaved: 'Há alterações que ainda não conseguimos gravar. Se sair agora, perdem-se.',
    leaveAnyway: 'Sair à mesma',
    stay: 'Ficar',
    stayed: 'Não conseguimos acabar a sessão, que continua aberta neste browser. Tente sair outra vez.',
    signOutHere: 'Sair desta empresa',
  },

  newSeries: {
    /** Nothing is missing for whoever has none of invoice-receipts. */
    missing: (kind: Creatable) => (kind === 'FR' ? 'Faturas-recibo' : `Falta uma série de ${seriesOf[kind].of}`),
    askAdministrator: 'Peça-a a um administrador desta empresa.',
    askInstallation: 'Peça-a a quem gere este programa.',
    start: (name: string) => `É o princípio do número, como em ${name}/1. Serve também nos anos seguintes.`,
    /** Whoever erased the code to write another one still has none. */
    create: (kind: Creatable, code: string) => `Criar a série ${seriesOf[kind].the}${code === '' ? '' : `: ${code}`}`,
    /** Nobody here knows which kind of accounting a company has, and only whoever runs the program creates those. */
    cashVat: 'Se está em IVA de caixa, peça-a antes a quem gere este programa.',
    /** What was cancelled or received after the copy has to be right before anyone issues. The command gives the list with the code. */
    fromACopy: 'Esta empresa foi reposta de uma cópia. Se ainda não fez o que está na lista que veio com o código, faça-o primeiro.',
    stays: 'Uma série não se apaga.',
    change: 'Mudar o código',
    use: (code: string) => `Usar ${code}`,
    code: 'Código',
    forever: 'Uma série não se apaga, e o código não volta a servir.',
    missingCode: 'Escreva o código.',
    used: {
      label: 'Já usou este código noutro programa, ou antes de repor uma cópia?',
      why: 'Se já o usou, dois documentos diferentes ficam com o mesmo número, e isso não se corrige.',
      /** Of the one that the program offers, when not even that one is certain. */
      nobodyKnows: 'Não sabemos se este código é novo. Responda «Não» só se tiver a certeza de que nunca o usou. Se não tiver, escolha outro.',
      no: 'Não',
      yes: 'Sim',
      unsure: 'Não sei',
    },
    another: (offered: string | null) => (offered === null ? 'Então escolha outro código.' : `Então escolha outro código, ou use ${offered}.`),
    wasTaken: (code: string) => `O código ${code} já não serve. Agora propomos outro.`,
    mayBeThere: 'O servidor não respondeu, e não sabemos se a série ficou criada. Carregue outra vez no botão: não cria duas.',
    created: (code: string) => `A série ${code} está criada`,
    there: (code: string) => `A série ${code} já estava criada`,
  },
  company: {
    title: 'Rascunhos',
    new: 'Nova fatura',
    none: 'Ainda não há rascunhos.',
    noneText: 'Uma fatura fica aqui desde que a começa até a emitir.',
    noneToRead: 'Não há faturas por emitir.',
    stopped: 'Nesta empresa não se pode emitir',
    stoppedText: `${STOPPED} Se tiver de faturar entretanto, use ${ELSEWHERE}.`,
    /** Of what isn't an invoice, and can't be made anywhere else. */
    stoppedOnly: STOPPED,
    /** Before it says where else to issue. */
    stoppedUnsure: 'Há uma fatura que talvez já tenha saído. Abra-a primeiro, para o confirmar.',
    withoutSeries: 'Sem ela não se pode começar uma fatura.',
    noCustomer: 'Sem cliente',
    finalConsumer: 'Consumidor final',
    lines: (many: number) => (many === 0 ? 'Sem linhas' : count(many, 'linha', 'linhas')),
    note: (number: string) => `Nota sobre a ${number}`,
    changed: (when: string, who: string | null) => (who ? `${when}, por ${who}` : when),
    unknownWhen: 'Não se sabe quando mudou',
    today: (hour: string) => `Hoje, ${hour}`,
    unsaved: 'Tem alterações por gravar',
    maybeIssued: 'Não sabemos se foi emitido',
    documents: 'Últimos documentos',
    noDocuments: 'Ainda não há documentos emitidos.',
    draftsLate: 'Os rascunhos estão a demorar. Quando chegarem, ficam por baixo dos documentos.',
    draftsBelow: 'Os rascunhos demoraram, e desta vez estão por baixo dos documentos.',
    cancelled: 'Anulado',
    creditedInPart: 'Com nota de crédito',
    kinds: {
      FT: 'Fatura', FS: 'Fatura simplificada', FR: 'Fatura-recibo', ND: 'Nota de débito', NC: 'Nota de crédito',
    },
    corrects: (number: string) => `corrige a ${number}`,
  },

  draft: {
    new: 'Nova fatura',
    title: 'Fatura por emitir',
    saved: (hour: string | null) => (hour ? `Gravado às ${hour}` : 'Gravado'),
    savedOnce: 'Rascunho gravado.',
    notStarted: 'Grava-se sozinho',
    saving: 'A gravar…',
    unsaved: 'Por gravar',
    /** It tries by itself. Whoever is writing hears why it isn't saved. */
    waiting: (code: Code | null) =>
      `${code === 'second_copy_stopped' ? SECOND_COPY : code === 'try_again' ? 'O servidor está ocupado.' : code === 'internal_error' ? 'Algo falhou no servidor.' : 'Sem ligação.'} O que escreveu está nesta página, e tentamos gravar outra vez.`,
    delete: 'Apagar o rascunho',
    deleteSure: 'Apagar este rascunho? Não se pode recuperar.',
    deleteChanged: 'Este rascunho mudou entretanto, e está aqui como ficou. Apagá-lo à mesma? Não se pode recuperar.',
    deleteYes: 'Apagar',
    deleteNo: 'Não apagar',
    deleted: 'Rascunho apagado.',
    undo: 'Desfazer',
    undone: (what: string) => `Desfeito: ${what}.`,
    did: {
      customer: 'cliente escolhido',
      repeated: (number: string) => `linhas da ${number} repetidas`,
      added: (line: number) => `linha ${line} junta`,
      removed: (line: number) => `linha ${line} tirada`,
      doubled: (line: number) => `linha ${line} duplicada`,
      moved: (line: number, to: number) => `linha ${line} passou para ${to}`,
      written: (what: LineField, line: number) => `${lineFields[what]} da linha ${line}`,
      vat: (line: number) => `IVA da linha ${line}`,
      exemption: (line: number) => `motivo da linha ${line}`,
      month: (line: number) => `mês da linha ${line}`,
      date: 'data',
      series: 'série',
      received: 'como recebeu',
    },

    /** Why pressing Enter chose nothing. */
    search: {
      waiting: 'Ainda estamos a procurar. Quando a lista aparecer, carregue outra vez.',
      lost: 'A lista mudou, e o que tinha marcado já não está nela. Escolha outra vez.',
    },
    /** Above names that only look like what was written (docs/contrato.md). */
    similar: (text: string) => `Não há «${text}». Parecidos:`,
    customer: {
      label: 'Para quem?',
      hint: 'Nome ou NIF do cliente',
      list: 'Clientes',
      final: 'Consumidor final',
      noNif: 'Sem NIF',
      nif: (nif: string) => `NIF ${nif}`,
      noAddress: 'sem morada',
      noCity: 'sem localidade',
      mayExist: (name: string) => `A ficha de «${name}» pode ter ficado criada. Se a fizer outra vez, vemos primeiro se já existe.`,
      mayChange: (name: string) => `Já tinha mandado gravar a ficha de «${name}», e o pedido não se chama de volta. A fatura mostra o que lá ficar.`,
      private: 'particular',
      isPrivate: 'Compra como particular',
      lastOne: (number: string, day: Day) => `${number}, ${f.dayAndMonth(day)}`,
      new: 'Cliente novo',
      newWith: (text: string) => `Cliente novo: «${text}»`,
      newWithNif: (nif: string) => `Cliente novo com o NIF ${nif}`,
      /** Of a NIF that no record has. The number doesn't say whether that person has an activity, and without a name the invoice doesn't serve them (docs/contrato.md). */
      unknownNif: (nif: string, asks: boolean) => `Nenhuma ficha tem o NIF ${nif}.${asks ? ' Para quem é a compra?' : ''}`,
      isNobody: (nif: string) => `${nif} é o número de quem não dá o NIF.`,
      onlyNif: (nif: string) => `Particular: usar só o NIF ${nif}`,
      onlyNifSub: 'Sem nome nem morada',
      forActivity: 'Empresa ou atividade: juntar nome e morada',
      forActivitySub: 'Precisa deles na fatura para deduzir o IVA',
      /** Of a condominium or an association, which is neither. */
      addName: 'Juntar nome e morada',
      whichOne: 'Escolha se o cliente é um particular, ou se compra para uma empresa ou atividade.',
      nameless: 'Particular, sem nome',
      isForActivity: 'É para uma atividade? Juntar nome e morada',
      /** Of who was chosen, and still isn't in the invoice: for whoever asks to review it, and in the place of the name. */
      waits: {
        doubtful: { why: 'Falta dizer se o NIF está certo.', name: 'NIF por confirmar' },
        making: { why: 'A fazer a ficha…', name: 'A fazer a ficha…' },
      },
      correctNif: 'Corrigir o número',
      rightNif: (nif: string) => `Está certo: usar o NIF ${nif}`,
      found: (many: number) => (many === 0 ? 'Nenhum cliente.' : `${count(many, 'cliente', 'clientes')}.`),
      nobody: (text: string) => `Nenhum cliente com «${text}». Experimente só o nome, ou só o número.`,
      many: 'Há mais do que um cliente com este texto. Escolha um da lista.',
      foundSimilar: (many: number) => `Nenhum cliente com este texto. ${count(many, 'parecido', 'parecidos')}.`,
      onlySimilar: 'Nenhum cliente tem este texto. Os da lista são só parecidos. Confirme o NIF. Crie um cliente novo só se não for nenhum destes.',
      onlySearch: (text: string) => `Procurou «${text}», mas falta carregar num cliente da lista.`,
      stay: (name: string) => `Para ficar com ${name}, carregue em Esc.`,
      stays: (name: string) => `Fica ${stop(name)}`,
      complete: 'Completar os dados',
      correct: 'Corrigir os dados',
      firstInvoice: 'Este cliente ainda não tem faturas.',
      failed: 'Não conseguimos procurar clientes.',
      linesOut: 'As linhas que vinham da última fatura do outro cliente saíram com ele.',
    },

    customerForm: {
      new: 'Cliente novo',
      edit: (name: string) => `Dados de ${name}`,
      editNameless: (who: string) => `Dados do ${who}`,
      nif: 'NIF',
      nifHint: 'Só o número, sem o país',
      name: 'Nome',
      address: 'Morada',
      postalCode: 'Código postal',
      city: 'Localidade',
      country: 'País',
      countryHint: (name: string | null) => name ?? 'Duas letras, como PT',
      nameOptional: 'Pode ficar vazio, se só lhe deram o NIF.',
      buysAs: 'Compra como',
      company: 'Empresa ou com atividade aberta',
      private: 'Particular',
      unknown: 'Não sei',
      buysAsHint: 'Uma empresa, ou quem tem atividade aberta, precisa do NIF e da morada na fatura.',
      create: 'Criar o cliente',
      save: 'Gravar os dados',
      working: 'A gravar…',
      lockedNif:
        'Já há documentos com este NIF, e por isso não se muda. Se estiver errado, crie outra ficha com o certo.',
      lockedName: 'Sem NIF, o nome já não se muda, porque há documentos com ele. Acrescente o NIF para o corrigir.',
      another: 'Criar outra ficha com estes dados',
      sameNif: (name: string | null) => (name === null ? 'Este NIF já tem ficha, sem nome.' : `Este NIF já é de ${stop(name)}`),
      sameName: (name: string) => `Já tem um cliente chamado ${stop(name)}`,
      use: (name: string) => `Usar ${name}`,
      createAnyway: 'Criar outra ficha à mesma',
      forever: 'Uma ficha não se apaga.',
      silent: 'O servidor não respondeu, e não sabemos se ficou gravado. Tente outra vez: não cria dois clientes.',
      unseen: 'Não conseguimos ver se já há um cliente com este NIF ou este nome. Uma ficha não se apaga: se puder, tente outra vez antes de gravar.',
      saveAnyway: 'Gravar à mesma',
      /** What they changed after asking to save it isn't there. */
      behind: 'A ficha já ficou gravada, mas sem o que escreveu depois. Grave outra vez.',
      conflict: 'Alguém mudou esta ficha entretanto. O que quer deixar?',
      mine: 'O que escrevi',
      theirs: 'O que lá está',
      empty: 'vazio',
      later: 'As faturas já emitidas não mudam.',
    },

    line: {
      caption: 'Linhas da fatura',
      heading: (line: number) => `Linha ${line}`,
      description: 'Descrição',
      quantity: 'Quantidade',
      price: 'Preço sem IVA',
      vat: 'IVA',
      net: 'Valor sem IVA',
      onlyVat: (amount: Decimal) => `Diferença de IVA: ${f.euros(amount)}`,
      actions: 'Ações',
      actionsOf: (line: number) => `Ações da linha ${line}`,
      up: 'Subir',
      down: 'Descer',
      double: 'Duplicar',
      remove: 'Tirar a linha',
      vatOf: (line: number) => `IVA da linha ${line}`,
      withoutVat: 'Sem IVA',
      exempt: 'Isento',
      notSubject: 'Não sujeito',
      exemption: 'Motivo da isenção',
      lastReason: (mention: string) => `Da última vez foi «${mention}».`,
      useReason: 'Usar este motivo',
      discount: (percent: Decimal) => `Com ${f.percent(percent)} de desconto.`,
      removeDiscount: 'Tirar o desconto',
      delivered: (day: Day) => `Entregue a ${f.day(day)}.`,
      removeDelivered: 'Usar a data da fatura',
      read: (text: string) => `Lido: ${text}`,
      was: (text: string) => `era ${text}`,
      notInTheLast: (number: string) => `Não estava na ${number}`,
      monthWas: (from: string, number: string) => `Era «${from}» na ${number}.`,
      monthPut: (month: number, now: number) => `Pusemos ${f.month(month)}, o mês a seguir, e não ${f.month(now)}, o da data.`,
      putBack: (from: string) => `Repor ${from}`,
      changeTo: (month: string) => `Mudar para ${month}`,
      keep: 'Manter',
      new: 'Nova linha',
      newHint: 'Serviço ou artigo',
      list: 'Última fatura, serviços e artigos',
      found: (many: number) => (many === 0 ? 'Nenhum serviço ou artigo.' : `${many === 1 ? '1 resultado' : `${many} resultados`}.`),
      many: 'Há mais do que um com este texto. Escolha um da lista.',
      foundSimilar: (many: number) => `Nada com este texto. ${count(many, 'parecido', 'parecidos')}.`,
      mayExist: (name: string) => `«${name}» pode ter ficado criado. Se o criar outra vez, igual, fica só um.`,
      wasBefore: ({ description, unit }: { description: string; unit: string }, { name, hasMore }: { name: string | null; hasMore: boolean }) =>
        `Foi criado como estava quando carregou no botão: «${description}», em ${unit}.${name === null ? '' : ' O nome que escreveu depois está só na linha nova.'}${hasMore ? ' O resto do que mudou depois não ficou.' : ''}`,
      onlySimilar: 'Nada tem este texto. Os da lista são só parecidos. Crie um novo só se não for nenhum destes.',
      none: 'Ainda não há serviços nem artigos. Escreva o nome do primeiro.',
      nothing: (text: string) => `Nada com «${text}».`,
      create: (text: string) => `Criar «${text}»`,
      failed: 'Não conseguimos procurar serviços e artigos.',
      halfWritten: (text: string) => `Falta juntar «${text}» à fatura. Carregue num resultado, ou limpe o texto.`,
      addLast: (number: string) => `Juntar as linhas da ${number}`,
    },

    repeat: {
      title: (number: string, day: Day) => `Repetir a ${number}, de ${f.dayAndMonth(day)}`,
      changes: (changes: { from: string; to: string }[]) =>
        `Muda: ${[...new Set(changes.map(({ from, to }) => `«${from}» passa a «${to}»`))].join('; ')}.`,
      stays: (said: string[]) => `Não muda: ${[...new Set(said)].map((it) => `«${it}»`).join(', ')}. Confirme.`,
      nothing: 'O resto fica igual.',
      failed: 'Não conseguimos ler a última fatura deste cliente. Pode escrever as linhas à mão.',
    },

    productForm: {
      title: 'Serviço ou artigo novo',
      description: 'Nome',
      descriptionHint: 'Depois da primeira fatura já não se muda. O mês e outros pormenores escrevem-se na linha.',
      kind: 'O que é',
      service: 'Serviço',
      product: 'Produto',
      unit: 'Unidade',
      units: ['un', 'h', 'dia', 'mês'],
      create: 'Criar e juntar à fatura',
      same: (name: string, unit: string) => `Já há um chamado «${name}», em ${unit}.`,
      use: 'Usar esse',
      createAnyway: 'Criar outro à mesma',
      working: 'A gravar…',
      silent: 'O servidor não respondeu, e não sabemos se ficou gravado. Tente outra vez: não cria dois.',
    },

    date: {
      label: 'Data',
      onIssue: (today: Day) => `No dia em que emitir. Hoje é ${f.day(today)}.`,
      other: 'Escolher outra data',
      field: 'Data da fatura',
      hint: 'Dia, mês e ano, como 27/12/2026',
      automatic: 'Usar o dia em que emitir',
      use: (day: Day) => `Usar ${f.dayAndMonth(day)}`,
    },
    series: { label: 'Série', cashVat: 'regime de IVA de caixa' },

    totals: {
      net: 'Sem IVA',
      vat: (category: string, percent: Decimal, region: string, base: Decimal | null) => {
        const name = category === 'ISE' ? 'IVA: isento' : category === 'NS' ? 'IVA: não sujeito' : `IVA ${vat(category, percent, region)}`
        return base === null ? name : `${name}, sobre ${f.euros(base)}`
      },
      gross: 'Total',
      updating: 'A calcular…',
      none: '—',
      incomplete: 'O total aparece quando as linhas estiverem completas.',
      failed: 'Não conseguimos calcular o total.',
      same: (number: string) => `O mesmo total da ${number}`,
      /**
       * Why the totals of a credit note aren't the ones of its lines. It says it in the words of the PDF (servidor/src/print.rs), and
       * which way in words, never with a sign.
       */
      settled: ({ net, vat, gross }: Settled) => {
        const settles = 'Esta nota acerta os cêntimos para que as notas somem o total da fatura'
        const cents = ([[net, 'valor sem IVA'], [vat, 'IVA'], [gross, 'total']] as const)
          .filter(([it]) => !isSameAmount(it, '0'))
          .map(([it, of]) => `${f.euros(it.replace('-', ''))} ${it.startsWith('-') ? 'a menos' : 'a mais'} no ${of}`)
        const last = cents.pop()
        // Only in a note from an older version: one rate has a cent more, and another one a cent less.
        if (last === undefined) return `${settles}, entre taxas de IVA.`
        return `${settles}: ${cents.length > 0 ? `${cents.join(', ')} e ` : ''}${last}.`
      },
      /** Next to the only total that isn't the sum of the lines. */
      dontAddUp: 'Calculado com os valores exatos. Pode diferir em cêntimos da soma das linhas, que estão arredondadas.',
      /** After what a note settles, if that doesn't explain everything. Its total isn't the one of the exact amounts, so it doesn't say so. */
      rounded: 'As parcelas que aqui se mostram estão arredondadas ao cêntimo.',
      /** Next to the total, in the words of the PDF, when what is above it doesn't add up to it. */
      exact: 'Os totais são calculados com os valores exatos. Podem diferir em cêntimos da soma dos valores que aqui se mostram, que estão arredondados.',
      last: (total: Decimal) => `A última foi de ${f.euros(total)}`,
      say: (total: Decimal) => `Total ${f.euros(total)}.`,
    },

    review: 'Rever',
    reviewing: 'A conferir…',
    look: (many: number) => `Confira ${many}`,
    lookThings: (many: number) => (many === 1 ? 'Confira 1 coisa' : `Confira ${many} coisas`),
    missing: (many: number) => `Faltam ${many} coisas para rever`,
    cannotReview: 'Só se pode rever depois de gravar.',
    openForm: 'Acabe primeiro esta ficha: grave ou cancele.',
    look1: 'Confira:',
    seeFirst: 'Ir para a primeira coisa a conferir',

    conflict: {
      title: (who: Who) =>
        who.is === 'me' ? 'Mudou este rascunho também noutro separador' : `${who.name ?? 'Outra pessoa'} mudou este rascunho ao mesmo tempo`,
      text: 'Escolha o que fica. Enquanto não escolher, nada se grava.',
      mine: 'O que escreveu aqui',
      theirs: (who: Who) => (who.is === 'me' ? 'O que gravou no outro separador' : `O que ${who.name ?? 'a outra pessoa'} gravou`),
      field: { series_id: 'Série', date: 'Data', customer: 'Cliente', lines: 'Linhas' } satisfies Record<Field, string>,
      dayOfIssue: 'O dia em que emitir',
      noLines: 'Nenhuma linha',
      /** The series goes with it. */
      received: 'Como recebeu',
      notReceived: 'Ainda sem pagamento',
      kindOf: (isPaid: boolean) => (isPaid ? 'de faturas-recibo' : 'de faturas'),
      done: 'Ficar com isto',
    },
    joined: (who: Who, what: Field[], asksReceived = false) => {
      const changed = list(what.map((it) => (it === 'series_id' && asksReceived ? 'como recebeu, ou a série' : fields[it])))
      return who.is === 'me' ? `Mudou ${changed} noutro separador. Já está aqui.` : `${who.name ?? 'Outra pessoa'} mudou ${changed}. Já está aqui.`
    },
    dismiss: 'Está bem',

    /** It couldn't be read, and whoever loads the page again may have asked to issue it. */
    unread: {
      /** The address doesn't say what it is, and nobody knows whether it's still to be issued. */
      page: 'Documento',
      title: 'Não conseguimos abrir este rascunho agora',
      // It can be a note, and nobody could read which.
      text: 'Se já carregou em «Emitir», pode ter saído: não faça outra fatura nem outra nota desta venda.',
    },
    /** Someone comes back to write in what they had asked to issue. */
    unsure: {
      title: 'A ver se este documento já saiu',
      asking: 'Pediu para o emitir, e o pedido ainda vai a caminho. Não escreva nada até sabermos.',
      /** `isMine` if it was asked from this page. If not, it can have been someone else. */
      looking: (isMine: boolean) => (isMine ? 'Pediu para o emitir e mudou de página antes da resposta. Estamos a ver o que aconteceu.' : 'Alguém já carregou em «Emitir» neste documento. Estamos a ver o que aconteceu.'),
      failed: (isMine: boolean) =>
        `${isMine ? 'Pode ter sido emitido, como estava quando o reviu.' : 'Alguém já carregou em «Emitir» neste documento, e pode ter saído.'} Enquanto não o soubermos, não se escreve aqui: o que escrevesse agora podia perder-se. Não faça outra fatura desta venda. «Tentar outra vez» só procura, e não emite.`,
    },
    /** It went out while someone was writing, from somewhere else. */
    wentOut: {
      title: 'Este documento já foi emitido',
      somehow: 'Foi emitido enquanto escrevia, a seu pedido, noutra página ou por outra pessoa.',
      byYou: 'Foi emitido enquanto escrevia, a seu pedido.',
      byOther: (user: string) => `Foi emitido enquanto escrevia, por ${user}.`,
      elsewhere: 'Foi emitido enquanto escrevia, noutra página.',
      text: 'O que escreveu depois não está nele, e já não se pode mudar. Copie-o, se ainda lhe fizer falta. Não faça outra fatura desta venda.',
      written: 'O que tinha escrito',
      see: 'Ver o documento',
    },
    gone: {
      draft_deleted: {
        title: 'Este rascunho foi apagado',
        text: 'Um rascunho apagado já não se emite. O que está nesta página pode passar para outro.',
        textOnly: 'Um rascunho apagado não se recupera.',
        action: 'Continuar num rascunho novo',
      },
      not_found: { title: 'Este rascunho não existe', text: 'Pode ter sido apagado, ou o endereço tem um engano.' },
      toList: 'Ir para os rascunhos',
      /** Whoever loads the page again after a lost answer may think that it was them. */
      alreadyIssued: (other: string | null) => `Este rascunho já tinha sido emitido${other === null ? '' : ` por ${other}`}. Este é o documento.`,
    },
    readOnly: {
      title: 'Fatura por emitir',
      reader: 'O seu acesso é só de consulta. Quem pode mudar ou emitir é quem passa faturas nesta empresa.',
      noteTitle: 'Nota por emitir',
    },
  },

  doubt: {
    open: (number: string) => `Abrir a ${number}`,
    text: (it: Doubt): string => {
      switch (it.is) {
        case 'repeated':
          return `Já emitiu a ${it.number} a este cliente, com o mesmo total e data de ${f.dayAndMonth(it.day)}.`
        case 'same_line':
          return `A linha ${it.line} é igual à linha ${it.as}.`
        case 'period':
          return `Linha ${it.line} fala de «${it.said}», como a última fatura. Não o sabemos mudar.`
        case 'month':
          return `Linha ${it.line} diz «${it.said}»${it.asInTheLast ? ', como a última fatura' : ''}, e a data é de ${f.month(it.now, it.withYear)}.`
        case 'amount': {
          const [now, before] = [it.now, it.before].map(it.field === 'price' ? f.price : f.number)
          const what = it.field === 'price' ? 'Preço' : 'Quantidade'
          return `${what} da linha ${it.line}: ${now}. É ${f.number(it.times)} vezes ${it.isMore ? 'mais' : 'menos'} do que na última fatura, que tinha ${before}.`
        }
        case 'vat':
          return `IVA da linha ${it.line}: na última fatura foi ${vat(it.before.vat_category, it.before.vat_percent, it.before.tax_region)}.`
      }
    },
  },

  review: {
    title: 'Emitir este documento de teste?',
    label: 'Documento a rever',
    date: 'Data',
    wasDate: 'o dia em que se emite',
    correct: 'Corrigir.',
    open: 'Abrir.',
    total: 'Total',
    missingLines: (number: string, lines: string[]) => `A ${number} tinha também: ${lines.join('; ')}.`,
    forever: 'Um documento emitido fica para sempre: já ninguém o muda nem o apaga.',
    number: 'O documento só recebe um número ao ser emitido. No cabeçalho aparecem os dados de quem produz o programa, e não os da sua empresa.',
    issuer: 'Emite:',
    askAboutVat: 'Se não sabe, pergunte ao contabilista.',
    confirm: 'Emitir',
    confirmFirst: 'Marque primeiro o que tem de confirmar.',
    seen: 'Já revi esta versão, com o que mudou.',
    notIssued: {
      signed_out: 'A sessão tinha acabado, e nada foi emitido. Já entrou outra vez: reveja o documento e emita-o.',
      must_change_password: 'Tinha de mudar a palavra-passe, e nada foi emitido. Já a mudou: reveja o documento e emita-o.',
      other_entry: 'Entretanto, alguém entrou outra vez neste browser, e nada foi emitido. Confirme o seu nome no topo, reveja o documento e emita-o.',
      company_unavailable: 'Esta empresa não abre, e nada foi emitido. Tentar outra vez não resolve: avise quem gere este programa. O rascunho está gravado.',
    },
    unknownUnavailable: 'Esta empresa não abre, e por isso não o conseguimos saber agora. Avise quem gere este programa.',
    checks: {
      /** What to say in the box of the ones that come with the words of the server, by their code. */
      others: {
        from_a_copy: 'Procurei no e-mail e nos PDF, e não o encontrei.',
        sale_stands: 'A venda aconteceu, e mantém-se.',
        less_than_invoice: 'Foram devoluções ou descontos verdadeiros.',
        cents_differ: 'Vi a diferença, e é dos arredondamentos.',
        vat_corrected_since: 'O IVA certo é o que está na fatura nova.',
        paid_earlier: 'As datas estão certas.',
        may_pay_invoice: 'É outra venda, e este dinheiro não é dessa.',
        repeated_payment: 'É outra venda, com o mesmo valor.',
        /** Whoever already has the money has to be able to say so: the paper says how it came in. */
        large_sale_in_cash: 'Recebi mesmo em numerário, e é o que fica escrito.',
      } as Readonly<Record<string, string>>,
      /** The same, for the ones that these screens don't know. */
      read: 'Li este aviso, e quero continuar.',
      /** For all of them at once: the server takes one answer. */
      unusual_vat_rate: (lines: number) => `Confirmei ${lines === 1 ? 'nesta linha' : `nestas ${lines} linhas`} a região, o tipo de IVA e a taxa`,
      future_date: (day: Day) => `A data está certa: ${f.day(day)}`,
      /** The contract only says the day, and only when the draft has no date. */
      clock_behind: (today: Day | null) =>
        `${today === null ? '' : `Para o servidor, hoje é ${f.day(today)}. `}Confirmei com quem gere este programa que o dia e a hora do servidor estão certos`,
    },
    back: 'Voltar a editar',
    issue: 'Emitir documento de teste',
    issuing: 'A emitir…',
    silence: 'A resposta está a demorar. Estamos a perguntar outra vez por este mesmo documento. Não feche a página.',
    changed: 'O que mudou desde que o reviu',
    differences: {
      customer: 'Os dados do cliente',
      date: (day: Day) => `A data, que passou a ${f.day(day)}`,
      lines: 'As linhas',
      paid: 'Como foi pago',
      total: (total: Decimal) => `O total, que passou a ${f.euros(total)}`,
      other: 'Os dados de uma ficha',
    },
    unknown: 'Não sabemos se o documento foi emitido',
    /** Asking again is the only way to know, and it's always safe. The text and the button say the same words. */
    unknownText: (login: string, isLater: boolean) =>
      `${isLater ? 'Depois de resolvido, carregue' : 'Carregue'} outra vez em «Emitir». Se já saiu, aparece o mesmo documento, e nunca um segundo. ${isLater ? '' : `Se não, sai em nome de ${login}. `}Não faça outra fatura desta venda.`,
    issueAgain: 'Emitir',
    /** For whoever opens the address later, who can be someone else. It says what is known, and asks for nothing. */
    wasTried: (login: string, isOver: boolean, button: string) =>
      `Alguém já carregou em «Emitir» neste documento. ${isOver ? `Se carregar em «${button}», aparece o mesmo documento, e nunca um segundo. Se ainda não existir, sai em nome de ${login}.` : 'Pode estar a sair agora.'}`,
    /** For whoever doesn't see the page change. */
    cameOut: 'Já saiu, e está aberto.',
    /** Someone asked again, and still nobody knows. The hour says that something happened. */
    stillUnknown: (hour: string) => `Às ${hour} voltámos a perguntar, e ainda não o encontrámos.`,
    unknownInDraft:
      'Carregue em «Rever» e emita este mesmo rascunho outra vez. Se já saiu, aparece o mesmo documento, e nunca um segundo. Não faça outra fatura desta venda.',
    unknownOutdated: 'Esta página está desatualizada. Recarregue-a, e procuramos logo o documento. Não faça outra fatura desta venda.',
    /** Of what someone asked for and nobody heard back about. */
    noAnswer: 'A resposta do servidor não chegou. Pode ser da rede.',
    /** The sentence of a stopped company says where else to issue, and whoever may already have issued it would do it twice. */
    stoppedBut: {
      invoice: 'Não sabemos se a fatura saiu. Não fature outra vez antes de o confirmar.',
      note: 'Não sabemos se a nota saiu. Não faça outra antes de o confirmar.',
      both: 'Não sabemos se os dois documentos saíram. Não fature outra vez antes de o confirmar.',
      receipt: 'Não sabemos se o recibo saiu. Não registe este pagamento noutra página antes de o confirmar.',
      /** An invoice that didn't go out isn't in the list, and there is nothing to find there. */
      ask: 'Ver se já saiu',
      asking: 'A ver…',
      notYet: (hour: string) => `Às ${hour} ainda não tinha saído. Veja outra vez daqui a uns minutos, porque o pedido pode ainda estar a acabar.`,
      see: (number: string) => `Ver ${number}`,
      invoiceOf: 'Ver o documento e os recibos dele',
      /** A request that the server already had can end after the company stopped, and only then is it in the list. */
      look: 'Se lá estiver, saiu. Se não estiver, veja outra vez daqui a uns minutos, porque o pedido pode ainda estar a acabar.',
      then: `Se continuar a não estar, use ${ELSEWHERE}.`,
      /** The same, for the button. There is no list to look at. */
      askLater: 'Se ainda não tiver saído, veja outra vez daqui a uns minutos, porque o pedido pode ainda estar a acabar.',
      thenAsked: `Se continuar sem sair, use ${ELSEWHERE}.`,
    },
    /**
     * Why the last request wasn't enough to know, while nobody does. Each one is only about that request, and never says whether
     * anything was issued or cancelled: one before it may have done it.
     */
    lastTry: {
      try_again: 'O servidor está ocupado. Espere um pouco antes de perguntar outra vez.',
      internal_error: 'Algo falhou no servidor. Se voltar a acontecer, fale com quem gere este programa.',
      signing_unavailable: 'O programa que assina os documentos não respondeu. Se voltar a acontecer, fale com quem gere este programa.',
      company_unavailable: 'Esta empresa não abre. Avise quem gere este programa.',
      second_copy_stopped: SECOND_COPY,
      signed_out: 'A sessão acabou a meio. Já entrou outra vez.',
      must_change_password: 'Teve de mudar a palavra-passe a meio. Já a mudou.',
      other_entry: 'Alguém entrou outra vez neste browser a meio. Confirme o seu nome no topo.',
      not_allowed: 'O seu acesso não permite isto. Peça a um administrador da empresa.',
      not_found: 'Pode já não ter acesso a esta empresa. Fale com um administrador.',
      company_stopped: 'A emissão está parada nesta empresa. Avise quem gere este programa.',
      key_reused: 'Há um problema com a chave que assina os documentos. Avise quem gere este programa.',
      key_not_proved: 'Há um problema com a chave que assina os documentos. Avise quem gere este programa.',
      no_producer: 'Esta versão do programa é só para desenvolver.',
      series_closed: 'A série está fechada.',
      series_before_certificate: 'A série é de antes do certificado. Peça outra a quem gere este programa.',
      needs_confirmation: 'Falta confirmar os avisos que estão em baixo.',
      draft_changed: 'Alguma coisa mudou. Veja-a em baixo antes de carregar.',
      draft_deleted: 'O rascunho foi apagado.',
      invalid_draft: 'O rascunho tem campos por corrigir.',
      invalid_receipt: 'O recibo tem campos por corrigir.',
      receipt_changed: 'Alguma coisa mudou nestes documentos. Veja-a em baixo antes de carregar.',
      invalid_fields: 'Há campos por corrigir.',
      already_issued: 'Este recibo já existe.',
      already_replaced: 'Já saiu uma fatura no lugar desta.',
      replacement_changed: 'Alguma coisa mudou na fatura, nas notas ou na ficha do cliente. Veja-a em baixo antes de carregar.',
      invalid_replacement: 'A fatura nova tem campos por corrigir.',
      invalid_request: 'Esta página está desatualizada. Recarregue-a para continuar.',
      other_site: 'Abra o programa no endereço habitual para continuar.',
      too_large: 'O pedido é demasiado grande.',
    } satisfies Record<AskedCode, string>,
  },

  correct: {
    start: 'Corrigir ou anular',
    title: (number: string) => `Corrigir ou anular ${number}`,
    of: (number: string) => `Documento de teste ${number}.`,
    what: 'O que aconteceu?',
    toDocument: 'Voltar ao documento',
    pending: 'Tem uma nota desta fatura por emitir. Se escolher agora outra resposta, o rascunho dela apaga-se.',
    goOn: 'Continuar',
    reader: 'O seu acesso é só de consulta. Para corrigir este documento, fale com a empresa.',
    alreadyCancelled: 'Este documento já está anulado. Não há mais nada a corrigir nele.',
    allCredited: 'Esta fatura já está toda creditada. Não leva outra nota de crédito, e só o preço ainda pode subir.',
    nothingLeft: 'Esta fatura já está toda creditada, e o cliente já não tem nada dela. Não há mais nada a corrigir.',
    whys: {
      returned: { name: 'O cliente devolveu, ou desistiu depois de receber', more: 'De tudo ou só de uma parte. Faz-se uma nota de crédito.' },
      price: { name: 'O preço mudou, ou há um desconto', more: 'Diz qual é o preço certo, e a nota leva a diferença.' },
      units: { name: 'As quantidades estão erradas', more: 'Faturou a mais, ou faltou alguma coisa.' },
      vat: { name: 'A taxa de IVA está errada', more: 'O preço sem IVA fica igual, e só se corrige o imposto.' },
      exemption: { name: 'O motivo da isenção está errado', more: 'Não havia IVA, e só a razão escrita é que é outra. Anula-se e faz-se outra.' },
      data: { name: 'Os dados estão errados', more: 'O NIF ou o nome do cliente, a data ou o serviço. Os valores estão certos.' },
      mistake: { name: 'Está repetida, ou a venda não existiu', more: 'Também se o cliente desistiu antes de receber, ou se saiu pela empresa errada. Anula-se.' },
      unpaid: { name: 'O cliente nunca pagou', more: 'A fatura não se corrige por isso. Veja o que fazer.' },
      note: { name: 'Esta nota foi um engano', more: 'Não houve devolução, desconto nem erro. Anula-se.' },
    } satisfies Record<Why | 'note', { name: string; more: string }>,
    unpaid: {
      title: 'O cliente nunca pagou',
      text: (number: string) => `${number} está certo, e não se anula nem se credita por não ter sido pago: a venda existiu.`,
      vat: 'O IVA de uma dívida que não se consegue cobrar tem regras próprias, no artigo 78.º-A do Código do IVA. Fale com o seu contabilista.',
    },
    units: {
      label: 'O que aconteceu às quantidades?',
      options: {
        more: 'Faturei unidades a mais, que nunca foram entregues',
        less: 'Ficaram unidades por faturar',
        back: 'Estavam certas, e o cliente devolveu depois',
      },
      less: (number: string) => `${number} fica como está. O que faltou vai noutra fatura, só com essas unidades.`,
      /** Código do IVA, article 36(1)(a), read on 28 December 2026. */
      lessDeadline: 'Essa fatura sai, o mais tardar, no 5.º dia útil depois da entrega. Se já passou, faça-a na mesma, e diga-o ao seu contabilista.',
    },
    when: {
      label: 'A fatura já saiu com o preço errado?',
      wrong: 'Sim, saiu errado',
      later: 'Não. Mudou depois, por um desconto ou por acordo',
    },
    linesTitle: {
      returned: 'O que sai da fatura?',
      units: 'Quantas foram a mais?',
      price: 'Qual é o preço certo, sem IVA?',
      vat: 'Qual é o IVA certo?',
    },
    all: 'Sai tudo',
    allWrong: 'Foi tudo a mais',
    everything: 'É tudo o que resta da fatura, por isso vai numa só nota.',
    onlyPrice: 'Ficou com tudo, e só paga menos?',
    fewer: (line: string) => `Menos uma unidade: ${line}`,
    more: (line: string) => `Mais uma unidade: ${line}`,
    unitsOf: (line: string) => `Unidades: ${line}`,
    leftOf: (count: Decimal, unit: string) => `Restam ${f.number(count)} ${unit}`,
    rightPrice: 'Preço certo',
    /** The hint goes away when they begin to write, and this stays: whoever meant 90 of the 100 in the invoice has to write 85.50. */
    rightPriceWithDiscount: 'Preço certo, já com o desconto',
    /** What they write is with the discount, so with one it has to say so: the price of the invoice is the one without it. */
    priceNow: (now: Readable, before: { price: Decimal; percent: Decimal } | null) =>
      before
        ? `Na fatura: ${f.price(before.price)}, com ${f.percent(before.percent)} de desconto. Agora fica em ${about(now)}. Escreva o preço já com o desconto, ou deixe em branco se está certo.`
        : `Agora é ${about(now)}. Deixe em branco se está certo.`,
    changes: (way: 'less' | 'more', by: Readable, count: Decimal, unit: string) =>
      `Cada unidade ${way === 'less' ? 'baixa' : 'sobe'} ${about(by)}, em ${f.number(count)} ${unit}.${by.isExact ? '' : ' A nota leva o valor exato.'}`,
    withoutDiscount: (percent: Decimal) => `É o preço sem o desconto de ${f.percent(percent)}. Se o desconto está certo, escreva o preço já com ele. Se não devia haver desconto, está bem assim.`,
    samePrice: 'É o preço de agora: esta linha não muda.',
    /** They wrote the price that they read, which is rounded. `exact` is how to say that it's that one and no other. With few units it isn't a cent, and the server says so. */
    sameAsItReads: (price: Decimal, exact: string) => `É o preço de agora, arredondado: esta linha não muda. Se forem muitas unidades e quiser exatamente ${f.price(price)}, escreva ${exact}.`,
    rightRate: 'IVA certo',
    rateNow: (rate: string) => `Na fatura: ${rate}.`,
    exemption: 'Porque não leva IVA?',
    onlyExemption: 'O IVA está certo, e só o motivo é outro?',
    wrong: {
      moreThanLeft: (count: Decimal, unit: string) => `Só restam ${f.number(count)} ${unit}.`,
      noReason: 'Escolha o motivo.',
    },
    nothing: {
      returned: 'Diga quantas unidades saem da fatura.',
      units: 'Diga quantas unidades foram a mais.',
      price: 'Escreva o preço certo de pelo menos uma linha.',
      vat: 'Escolha o IVA certo de pelo menos uma linha.',
    },
    bothPrices: 'Uma nota só pode baixar ou só pode subir preços. Faça primeiro uma, e depois a outra.',
    bothRates: 'Uma nota só pode baixar ou só pode subir o IVA. Faça primeiro uma, e depois a outra.',
    private: {
      label: 'O cliente é um particular?',
      yes: 'Sim, é um particular',
      no: 'Não, é uma empresa ou tem atividade',
      title: 'Em regra, não se emite nada',
      text: 'Um particular já pagou o IVA dentro do preço, e cobrar-lho agora não é o normal. O imposto que falta continua a ser devido por si. Antes de fazer alguma coisa, fale com o seu contabilista.',
      noNif: 'Sem NIF na fatura, o cliente conta como particular. Se é uma empresa, diga-o ao contabilista.',
    },
    changed: {
      title: (number: string) => `Alguém mudou ${number} entretanto`,
      text: 'A correção que estava a fazer não foi gravada. Veja se o que lhe falta corrigir já está feito. Se não estiver, escreva outra vez só o que falta.',
      /** They come back to what they had written before the other person did it. */
      wasOld: 'O que tinha escrito sobre esta fatura era de antes disso, e já não conta. Veja se já está corrigido. Se não estiver, escreva só o que falta.',
      notes: 'As notas que já contam:',
      left: 'O que ainda se pode corrigir:',
      leftOf: (description: string, count: Decimal, unit: string, value: Decimal | null) =>
        `${description}: ${f.number(count)} ${unit}${value === null ? '' : `, ${f.euros(value)} sem IVA`}.`,
      seen: 'Já vi o que mudou, e quero corrigir mais do que isso.',
    },
    /** One note goes one way, and the values say by how much. */
    noteBy: (kind: 'NC' | 'ND', gross: Decimal, user: string) => `${kind === 'NC' ? 'tirou' : 'acrescentou'} ${f.euros(gross)}. Emitida por ${user}.`,
    reason: 'Motivo',
    reasonHint: 'Vai escrito na nota.',
    noReason: 'Escreva o motivo.',
    suggestions: 'Motivos frequentes',
    left: (count: number) => `Pode ter mais ${count === 1 ? '1 caráter' : `${count} carateres`}.`,
    reasons: {
      returned: ['Devolução', 'O cliente desistiu'],
      units: ['Unidades faturadas a mais'],
      priceWrong: ['Preço errado na fatura'],
      priceLater: ['Desconto', 'Preço acordado depois'],
      vat: ['Taxa de IVA errada'],
      exemption: ['Motivo da isenção errado'],
      data: ['Dados do cliente errados', 'Data errada', 'Descrição errada'],
      mistake: ['Fatura repetida', 'A venda não existiu', 'Emitida pela empresa errada'],
      note: ['Nota emitida por engano'],
    },
    deadline: {
      title: 'Até quando',
      later: 'O IVA recupera-se até ao fim do período de imposto seguinte àquele em que isto aconteceu.',
      goods: 'Se foram bens, o documento da devolução sai até ao 5.º dia útil seguinte.',
      debit: 'O IVA que a nota acrescenta é para entregar, como o de uma fatura. Confirme em que declaração.',
      tooMuch: 'Corrigir um valor a mais é facultativo, e o IVA recupera-se em dois anos.',
      tooLittle: 'Corrigir um valor a menos é obrigatório. Não tem penalidade até ao fim do período seguinte ao da fatura.',
      vatTooMuch: 'O IVA cobrado a mais recupera-se em quatro anos.',
      vatTooLittle: 'O imposto que falta entrega-se com uma declaração de substituição do período da fatura.',
      confirm: 'Confirme com o seu contabilista.',
    },
    withoutSeries: 'Sem ela não se pode fazer esta nota.',
    review: 'Rever a nota',
    /** A test document goes to nobody and takes no VAT, so what follows is about a real one. */
    whatHappens: (isTest: boolean) => (isTest ? 'O que aconteceria, se não fosse um teste' : 'O que acontece'),

    note: {
      title: (kind: string) => `Emitir esta ${kind.toLowerCase()} de teste?`,
      issue: (kind: string) => `Emitir ${kind.toLowerCase()} de teste`,
      corrects: 'Corrige a',
      reason: (reason: string) => `Motivo: ${reason}`,
      startAgain: 'Apagar e voltar a escolher',
      cannot: 'Esta nota ainda não se pode emitir',
      changed: 'Esta nota foi escrita antes disso. Se era para corrigir a mesma coisa, apague-a. Se não, confira outra vez os valores antes de emitir.',
      seen: 'Já vi o que mudou, e quero emitir mais esta nota.',
      already: (number: string) => `${number} já tem notas`,
      sameThing: 'Confirme que esta não é para corrigir a mesma coisa.',
      unknown: 'Não sabemos se a nota foi emitida',
      unknownText: (login: string, isLater: boolean) =>
        `${isLater ? 'Depois de resolvido, carregue' : 'Carregue'} outra vez em «Emitir». Se já saiu, aparece a mesma nota, e nunca uma segunda. ${isLater ? '' : `Se não, sai em nome de ${login}. `}Não faça outra nota desta venda.`,
      /**
       * With how much the invoice stays (docs/contrato.md, `invoice_after`). The program doesn't know if the money was given back, nor if
       * there is some that nobody registered: without a receipt, what was paid is still in what is missing.
       */
      after: {
        total: (it: Decimal) => `A fatura fica em ${f.euros(it)}.`,
        outstanding: (it: Decimal) => `Falta receber ${f.euros(it)}.`,
        toReturn: (it: Decimal) => `Há ${f.euros(it)} a devolver, se ainda não os devolveu.`,
        ifPaid: (isAll: boolean) => `Se o cliente já pagou, devolva-lhe ${isAll ? 'o dinheiro' : 'a diferença'}.`,
        ifPaidTheRest: 'Se já pagou o resto, devolva-lhe também a diferença.',
        /** It counts as paid, and never came in. */
        withheld: (it: Decimal) => `Nesta fatura, o cliente reteve ${f.euros(it)} de imposto, que não lhe chegaram. Antes de devolver, fale com o contabilista.`,
        inDebitNotes: (it: Decimal) => `Nas notas de débito faltam ${f.euros(it)}, que se recebem à parte.`,
        notYet: 'Corrija a nota para ver com quanto fica a fatura.',
      },
      /**
       * To take back the VAT of a note, the law asks for a proof that the customer knew of it, or that they got the tax back (Código do IVA,
       * article 78(5)). These are the ones that the AT takes, from anyone (Ofício-Circulado n.º 25131/2026, 12 to 16 and 18, and examples 2 to
       * 4). Nobody at a counter writes back, so whoever buys as a person isn't asked for it.
       */
      proof: (isPrivate: boolean, atRisk: AtRisk | null): string[] => [
        ...(isPrivate && atRisk ? [] : ['Envie a nota ao cliente.']),
        ...(atRisk === null
          ? []
          : [
              `Guarde uma destas provas: ${isPrivate ? '' : 'a resposta do cliente a confirmar que a recebeu, '}o duplicado da nota assinado ${isPrivate ? 'pelo cliente' : 'por ele'}, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota.`,
              withoutProof(atRisk, 'desta nota'),
            ]),
      ],
      /** What happens to the invoice, to the customer and to the VAT. `after` is with how much the invoice stays. */
      effects: {
        returned: (number: string, gross: Decimal, after: string, proof: string[]) => [
          `${number} fica, e a nota tira-lhe ${f.euros(gross)}.`,
          after,
          ...proof,
        ],
        less: (number: string, gross: Decimal, after: string, proof: string[]) => [
          `${number} fica, e a nota tira-lhe ${f.euros(gross)}.`,
          after,
          ...proof,
        ],
        more: (number: string, gross: Decimal, after: string) => [
          `${number} fica, e a nota acrescenta-lhe ${f.euros(gross)}.`,
          after,
          `O cliente passa a dever mais ${f.euros(gross)}. Envie-lhe a nota.`,
          'O IVA da nota é para entregar, como o de uma fatura. Confirme em que declaração.',
        ],
        vat_less: (number: string, gross: Decimal, after: string, proof: string[]) => [
          `O preço sem IVA de ${number} não muda. A nota tira-lhe ${f.euros(gross)} de IVA.`,
          after,
          ...proof,
        ],
        vat_more: (number: string, gross: Decimal, after: string) => [
          `O preço sem IVA de ${number} não muda. A nota acrescenta-lhe ${f.euros(gross)} de IVA.`,
          after,
          'O cliente passa a dever essa diferença. Envie-lhe a nota.',
          'O imposto que falta entrega-se com uma declaração de substituição do período da fatura.',
        ],
        replaced: (number: string, gross: Decimal, after: string) => [
          `${number} fica creditada por inteiro. A nota tira-lhe ${f.euros(gross)}.`,
          'Se é para a trocar por outra com o cliente certo, pare aqui. Volte atrás e escolha «Os dados estão errados».',
          `Se não é, ${inside(after)}`,
          'Envie a nota ao cliente. Se já declarou o IVA, fale com o contabilista.',
        ],
      } satisfies Record<Effect, (number: string, gross: Decimal, after: string, proof: string[]) => string[]>,
    },

    /** The page couldn't be read, and whoever loads it again may have asked to cancel. */
    unread: 'Se já carregou em «Anular», pode ter ficado anulado. Veja como está antes de escolher outra coisa.',
    /** Someone asked for it and left before knowing. */
    attempted: {
      see: 'Ver o que aconteceu',
      look: 'Ver agora',
      other: 'Escolher outra coisa',
      cancel: {
        going: { title: 'Ainda estamos a anular', text: (number: string) => `Pediu para anular ${number} e mudou de página. O pedido já tinha seguido, e ainda não teve resposta. Espere aqui um momento.` },
        done: { title: 'Ficou anulado', text: (number: string) => `O servidor anulou ${number}, como pediu, já depois de mudar de página.` },
        nothing: { title: 'Nada foi anulado', text: (number: string) => `O servidor recusou o pedido para anular ${number}. Pode escolher outra vez o que aconteceu.` },
        unknown: { title: 'Não sabemos se ficou anulado', text: (number: string) => `Pediu para anular ${number} e mudou de página antes da resposta. Pode ter ficado anulado. Veja como está antes de escolher outra coisa.` },
        seen: (hour: string) => `Às ${hour} ainda não estava anulado. Se escolher outra coisa, confirme no fim que continua assim.`,
        again: 'Voltar a anular',
        show: 'Ver o documento anulado',
      },
      note: {
        going: { title: 'Ainda estamos a emitir a nota', text: (number: string) => `Pediu uma nota sobre ${number} e mudou de página. O pedido já tinha seguido, e ainda não teve resposta. Espere aqui um momento.` },
        done: { title: 'A nota foi emitida', text: (number: string) => `A nota sobre ${number} foi emitida, como pediu, já depois de mudar de página.` },
        nothing: { title: 'A nota não foi emitida', text: (number: string) => `O servidor recusou a nota sobre ${number}. Se escolher outra coisa, apagamos o rascunho dela.` },
        unknown: { title: 'Não sabemos se a nota foi emitida', text: (number: string) => `Pediu uma nota sobre ${number} e mudou de página antes da resposta. Pode ter sido emitida. Veja como está antes de escolher outra coisa.` },
        seen: (hour: string) => `Às ${hour} ainda não tinha sido emitida. Se escolher outra coisa, apagamos o rascunho dela, e já não pode sair.`,
        again: 'Voltar à nota',
        show: 'Ver a nota',
      },
      replacement: {
        going: { title: 'Ainda estamos a emitir a fatura certa', text: (number: string) => `Pediu outra fatura no lugar de ${number} e mudou de página. O pedido já tinha seguido, e ainda não teve resposta. Espere aqui um momento.` },
        done: { title: 'A fatura certa foi emitida', text: (number: string) => `A fatura no lugar de ${number} foi emitida, como pediu, já depois de mudar de página.` },
        nothing: { title: 'A fatura certa não foi emitida', text: (number: string) => `O servidor recusou a fatura no lugar de ${number}.` },
        unknown: { title: 'Não sabemos se a fatura certa foi emitida', text: (number: string) => `Pediu outra fatura no lugar de ${number} e mudou de página antes da resposta. Pode ter sido emitida. Veja como está antes de escolher outra coisa.` },
        seen: (hour: string) => `Às ${hour} ainda não tinha sido emitida. Se escolher outra coisa, confirme no fim que continua assim.`,
        again: 'Voltar à fatura certa',
        show: 'Ver a fatura certa',
      },
      receipt: {
        going: { title: 'Ainda estamos a emitir o recibo', text: () => 'Pediu este recibo e mudou de página. O pedido já tinha seguido, e ainda não teve resposta. Espere aqui um momento, e não registe o mesmo dinheiro outra vez.' },
        done: { title: 'O recibo foi emitido', text: () => 'O recibo foi emitido, como pediu, já depois de mudar de página.' },
        nothing: { title: 'O recibo não foi emitido', text: () => 'O servidor recusou o recibo que pediu.' },
        unknown: { title: 'Não sabemos se o recibo foi emitido', text: () => 'Pediu este recibo e mudou de página antes da resposta. Pode ter sido emitido.' },
        seen: (hour: string) => `Às ${hour} ainda não tinha sido emitido.`,
        again: 'Voltar ao recibo',
        show: 'Ver o recibo',
      },
    },
    cancel: {
      button: (number: string) => `Anular ${number}`,
      working: 'A anular…',
      silence: 'A resposta está a demorar. Estamos a perguntar outra vez. Não feche a página.',
      unavailable: 'Esta empresa não abre, e nada foi anulado. Tentar outra vez não resolve: avise quem gere este programa.',
      unknown: 'Não sabemos se ficou anulado',
      unknownText: (number: string, isLater: boolean) => `${isLater ? 'Depois de resolvido, carregue' : 'Carregue'} outra vez em «Anular ${number}». Se já estiver anulado, fica como está. Até saber, não faça outra fatura nem uma nota.`,
      trueNote: 'Se a devolução, o desconto ou o erro existiram, a nota está certa e não se anula, nem para acertar contas.',
      blocked: (number: string) => `${number} ainda não se pode anular`,
      /** What is in the way, by what happened. With wrong data the sale is true, and so are its notes. */
      blockedBy: {
        mistake: {
          notes: 'Se estas notas também foram um engano, anule-as primeiro:',
          receipts: 'Se estes recibos também foram um engano, anule-os primeiro:',
          end: 'Se a venda existiu, isto não se anula: volte atrás e diga o que aconteceu.',
        },
        data: {
          notes: 'A venda existiu, e estas notas corrigem-na. Não foram um engano, por isso não se anulam, e enquanto contarem a fatura também não:',
          receipts: 'Se tudo voltar, comece por anular o recibo, que tem o mesmo engano, e só depois a fatura. Se não voltar, fale com o contabilista: este programa ainda não passa para outra fatura o que já foi pago. Os recibos são estes:',
          end: 'Por isso, os dados errados não se corrigem aqui. Fale com o seu contabilista.',
        },
      },
      original: {
        label: 'O original ficou com o cliente?',
        never: 'Não, nunca lhe chegou',
        back: 'Já o devolveu ou apagou',
        kept: 'Sim, ainda o tem',
      },
      neverLeft: 'Não há registo de alguém ter descarregado o original.',
      itLeft: 'O cliente recebeu-o. Se não marcar, diz que nunca o teve.',
      left: {
        title: 'O original foi descarregado entretanto',
        text: 'Alguém o descarregou depois de abrir este ecrã, e pode já o ter enviado ao cliente. Nada foi anulado. Pergunte primeiro, e responda outra vez.',
      },
      kept: {
        title: 'Enquanto o cliente o tiver, não se pode anular',
        data: 'Peça-lhe que o devolva ou apague, e anule só depois. Foi por email? Peça-lhe que o apague e lho confirme por escrito. Se tiver dúvidas, fale com o contabilista.',
        /** There is no sale to invoice again. */
        mistake: 'Peça-lhe que o devolva ou apague, e depois anule. Se não der, fale com o contabilista antes de fazer outra coisa. Pergunte se pode creditar tudo.',
        exemption: 'Peça-lhe que o devolva ou apague. Depois anule, e faça outra com o motivo certo. Se não der, fale com o contabilista antes de fazer outra coisa. Pergunte se pode creditar tudo e faturar de novo.',
      },
      reasonHint: 'Fica guardado com a anulação.',
      effects: {
        ends: (number: string) => `${number} deixa de valer. Não se pode voltar atrás.`,
        noteEnds: 'Esta nota deixa de contar. Não se pode voltar atrás.',
        customer: 'O cliente não pode ficar com ele.',
        customerNote: 'O cliente não pode ficar com ela.',
        data: 'O IVA fica igual. Só falta a fatura certa: faça-a a seguir.',
        exemption: 'Anule e faça outra. Se já declarou o IVA, fale com o contabilista.',
        vat: 'Se a declaração do IVA desse período já seguiu, é preciso substituí-la. Fale com o contabilista.',
        note: 'Se já declarou o IVA dela, fale com o contabilista.',
        saft: 'Se já comunicou o mês deste documento à AT, exporte e entregue outra vez o ficheiro desse mês.',
      },
      administrator: {
        title: 'Só um administrador pode anular',
        text: 'Envie-lhe este endereço. Ele só tem de responder às mesmas perguntas.',
      },
    },
  },

  document: {
    /** A note always says that it's one. */
    title: (note: string | null, number: string) => `${note ?? 'Documento'} de teste ${number}`,
    issued: (note: string | null, number: string) => (note ? `${note} de teste ${number} emitida` : `Documento de teste ${number} emitido`),
    label: 'Documento',
    by: (company: string, user: string, when: string) => `Emitido por ${company}, com o utilizador ${user}, ${when}`,
    at: (day: Day, hour: string) => `a ${f.day(day)} às ${hour}`,
    atcud: 'ATCUD',
    different: 'Este documento não é igual ao que reviu',
    differentText: 'Outra pessoa mudou o rascunho e emitiu-o antes. Confira o que saiu.',
    byOther: (user: string) => `Quem emitiu foi ${user}`,
    byOtherText: 'Outra pessoa emitiu este mesmo rascunho antes de si. Só há um documento, e saiu em nome dela.',
    download: 'Descarregar PDF',
    downloading: 'A fazer o PDF…',
    /** A test document goes to nobody. */
    original: (isTest: boolean) =>
      `O primeiro PDF é o original, e só sai uma vez. ${isTest ? 'É para experimentar: não o envie a ninguém.' : 'É o que se envia ao cliente.'} Guarde-o antes de sair desta página. Os seguintes dizem que são 2.ª via.`,
    second: 'O original já saiu do servidor. Se não o tem, envie a 2.ª via.',
    gotOriginal: (name: string) => `Descarregou o original, ${name}.`,
    gotSecond: (name: string) => `Descarregou uma 2.ª via, ${name}.`,
    again: 'Guardar outra vez este mesmo ficheiro',
    held: 'O PDF está pronto, mas falhou a ligação. Não feche esta página: guarda-se sozinho quando ela voltar.',
    lost: 'O PDF não chegou, mas pode ter sido feito. Se foi, o próximo já diz que é 2.ª via.',
    reader: (isTest: boolean) =>
      `O original ainda não saiu, e só sai uma vez. ${isTest ? 'É para experimentar, e não vai para ninguém.' : 'É o que vai para o cliente.'} Antes de o descarregar, fale com a empresa.`,
    readerSure: 'Descarregar o original à mesma',
    new: 'Nova fatura',
    repeat: 'Repetir',
    toList: 'Rascunhos e documentos',
    cancelled: (day: string, reason: string) => `Foi anulado a ${day}. Motivo: ${reason}`,
    corrects: 'Corrige a',
    reason: (reason: string) => `Motivo: ${reason}`,
    correct: 'Corrigir ou anular',
    hasNotes: 'Esta fatura já foi corrigida por',
    allCredited: 'Esta fatura está toda creditada, por',
    /** The new one says when the sale really was (docs/contrato.md). */
    afterCancelled:
      'Se esta venda não tem outra fatura e é desta empresa, falta a fatura certa. O rascunho copia o cliente e a data da entrega desta, que podem ser o que estava errado: confira-os.',
    afterCredited: 'Se a creditou por ter o cliente errado, e a venda se mantém, falta a fatura certa.',
    sameSale: 'Fazer a fatura certa',
    gone: 'Este documento não existe',
    goneText: 'O endereço pode ter um engano.',
  },

  /** Registering what someone paid. */
  /** In the draft of a sale, only with a series of invoice-receipts. */
  received: {
    ask: 'Como recebeu?',
    notYet: 'Ainda não recebi',
    /** As in a receipt. What isn't here, such as PayPal, has the same code as MB WAY (Portaria n.º 302/2016, annex I, 4.1.4.20.6.1). */
    ways: { NU: 'Dinheiro', CD: 'Cartão de débito', CC: 'Cartão de crédito', OU: 'MB WAY', TB: 'Transferência' },
    other: 'Outra',
    part: 'Só uma parte',
    missing: 'Diga como recebeu, ou que ainda não recebeu.',
    which: 'Qual?',
    howMuch: 'Quanto?',
    howMuchBy: (how: PaymentMechanism) => `Quanto, ${SAID_BY[how]}?`,
    partHint: 'A fatura sai pelo total. Logo a seguir, abre-se o recibo do que já recebeu.',
    /** Before the series and the payments change by themselves. */
    isAll: 'Isso é o total, ou mais. Se recebeu tudo, diga antes como.',
    all: (amount: Decimal, day: Day | null) => `Recebeu ${f.euros(amount)}, ${day === null ? 'hoje' : `a ${f.day(day)}`}.`,
    /** Of two people that answered at the same time. `null` while the amount is still to be written. */
    onlyPart: (amount: Decimal | null) => (amount === null ? 'Só uma parte' : `Só uma parte: ${f.euros(amount)}`),
    /**
     * All of what a draft says of it, or two answers that aren't the same would read the same. With only one way there is no amount: it's all
     * that there is to receive.
     */
    everything: ({ payments, withholdings, waives_withholding: waives }: Pick<SaveDraft, 'payments' | 'withholdings' | 'waives_withholding'>) => {
      const ways = payments.map(({ mechanism, amount, date }) => {
        const how = `${amount === null ? '' : `${f.euros(amount)} `}${mechanism === null ? 'sem dizer como' : SAID_BY[mechanism]}`
        return date === null ? how : `${how}, a ${f.day(date)}`
      })
      const [only, ...more] = payments
      const kept = withholdings.map(({ kind, description, amount }) =>
        `Imposto retido: ${amount === null ? 'sem valor' : f.euros(amount)}, ${kind === null ? 'sem razão' : `${kind === 'IS' ? 'Imposto do Selo' : kind}, ${description ?? 'sem razão'}`}`)
      return [
        more.length === 0 && only?.amount === null ? `Tudo, ${ways.join()}` : `Tudo: ${list(ways)}`,
        ...kept,
        ...(waives ? [withholdings.length > 0 ? 'Dispensa de retenção no resto' : 'Dispensa de retenção'] : []),
      ].join('\n')
    },
    /** The invoice was in cash accounting, and the server issues no invoice-receipts there. */
    notCashVat: 'Esta fatura-recibo sai fora do regime de IVA de caixa: o programa ainda não as passa nesse regime. Se precisa dele, escolha «Ainda não recebi» e fale com o contabilista.',
    adds: (amount: Decimal) => `Ao todo, têm de dar ${f.euros(amount)}.`,
    when: 'Em que dia recebeu?',
    otherDay: 'Recebi noutro dia',
    /** Only the person knows it: the page loaded again, or somebody else answered that it was paid. */
    whichSeries: 'Escolha a série desta fatura. Esta página não sabe qual era.',
    drop: (at: number) => `Tirar a ${at}.ª maneira`,
    keepsTax: 'O cliente reteve imposto',
    withheld: { ask: 'O cliente reteve imposto (retenção na fonte)?', answers: { no: 'Não', yes: 'Sim', waived: 'Não, porque tenho dispensa' } },
    /** In the review, as the paper says it. */
    paper: {
      paid: (day: Day, isOwedNothing: boolean) => `Pago: ${f.day(day)}.${isOwedNothing ? ' Nada a pagar.' : ''}`,
      by: (how: PaymentMechanism) => `Recebido ${PAID_BY[how]}`,
      /** Whoever chose it in the draft would think that it's a mistake. */
      isMbWay: 'É assim que o papel diz MB WAY.',
      withheld: (kind: WithholdingKind) => `Retenção na fonte de ${kind === 'IS' ? 'Imposto do Selo' : kind}`,
      /** Before the sentence of the law, which can't change, when some tax was withheld too. */
      rest: 'Na parte restante:',
      /** With more laws than what fits, the paper only has the sums. */
      askForEach: 'O valor retido por cada lei pode ser pedido a quem emitiu esta fatura-recibo.',
      label: 'Como foi pago',
    },
    /** Before confirming that it's another sale. */
    payThat: (number: string) => `Registar antes o pagamento da ${number}`,
    noLonger: (number: string) => `A ${number} já não tem nada por receber. Volte a editar, e reveja outra vez.`,
    /** After an invoice of which only a part came in. */
    /** Somebody else already registered money of it. */
    maybeThat: (many: number, amount: Decimal) => `${many === 1 ? 'Veja se é dos' : 'Veja se algum é dos'} ${f.euros(amount)} que recebeu.`,
    itIs: 'Já está registado',
    /** The receipts couldn't be read. */
    cannotTell: (amount: Decimal) => `Recebeu ${f.euros(amount)}, e não conseguimos ver se já têm recibo.`,
    /** After an answer that got lost, this page loaded again. What came in of an invoice isn't in the server. */
    forgotten: 'Esta página recarregou, e já não sabe como recebeu. Se recebeu uma parte, registe-a depois de emitir.',
    register: (amount: Decimal) => `Registar os ${f.euros(amount)}`,
    registerNow: 'Se já recebeu uma parte, registe-a agora.',
    leftToDo: (number: string, amount: Decimal) => `${number} já saiu. Falta o recibo dos ${f.euros(amount)} que recebeu.`,
    /** Whoever cancels one, or finds out that the money never came. */
    didNotCome: 'O dinheiro não chegou? Anule-a e passe uma fatura.',
    cancelIt: 'Anular esta',
    /** Of the ones that are cancelled, written in the document. */
    neverCame: 'O dinheiro não chegou',
    /** `null` if it came in more than one way: nobody adds them up here. */
    ifKept: (amount: Decimal | null) => `Se ficou com ${amount === null ? 'o dinheiro' : `os ${f.euros(amount)}`}, falta passar o documento certo.`,
    /** The new one has to say which one it corrects (Ofício-Circulado n.º 25131/2026, 66), and nobody can write it in a draft. */
    ifCredited: (amount: Decimal | null) => `Se ficou com ${amount === null ? 'o dinheiro' : `os ${f.euros(amount)}`}, fale com o contabilista antes de passar outro documento.`,
    noSwap: 'Uma fatura-recibo diz que já está paga, e ainda não se troca por outra num só passo. Se o cliente lhe devolveu o original, anule-a e passe outra, com o dia em que recebeu. Se não, fale com o contabilista.',
    /** In a company without that series, where someone registers money of the same day. */
    suggest: 'Recebe na hora? Com uma série de faturas-recibo, passa a fatura e o recibo de uma só vez.',
    createIt: 'Criar essa série',
    /** What changes for everyone in the company. */
    nowAsks: 'Nas próximas faturas, perguntamos como recebeu.',
    title: 'Emitir esta fatura-recibo de teste?',
    next: (amount: Decimal) => `Depois de emitir, regista os ${f.euros(amount)} que já recebeu.`,
  },
  receive: {
    title: 'Registar pagamento',
    receipts: 'Pagamentos',
    left: (outstanding: Decimal) => `Sem recibo: ${f.euros(outstanding)}.`,
    toReturn: (amount: Decimal) => `Tem ${f.euros(amount)} creditados a mais do que falta pagar. Se o cliente já pagou, esse dinheiro é dele, a não ser que já lho tenha dado.`,
    already: (many: number) => (many === 1 ? 'Já tem um recibo' : `Já tem ${many} recibos`),
    alreadyText: 'Confirme que vai registar outro dinheiro.',
    /** It changed, and has no receipt now. */
    none: 'Não tem nenhum recibo',
    /** Before knowing which ones. */
    hasSome: 'Já tem recibos',
    reading: 'A ver quais são…',
    /** After pressing the button, before anything goes out. */
    looking: 'A conferir os recibos…',
    /** The server has something new, and it couldn't be read. */
    unsure: {
      title: 'Os recibos que já vimos',
      some: 'Não conseguimos confirmar se já há outros. Tente outra vez, em baixo.',
      none: 'Não conseguimos confirmar se já tem recibos. Tente outra vez, em baixo.',
    },
    receiptsOf: (number: string) => `Recibos que ${number} já tem:`,
    /** For who can't see the summary. */
    heard: (total: Decimal) => `Fica pago: ${f.euros(total)}.`,
    receiptOf: (day: Day, amount: Decimal) => `de ${f.day(day)}, com ${f.euros(amount)} deste documento`,
    howMuch: 'Quanto recebeu?',
    owed: (outstanding: Decimal) => `Falta recibo de ${f.euros(outstanding)}.`,
    when: 'Quando recebeu?',
    whenHint: 'Dia, mês e ano, como 27/01/2027',
    how: 'Como?',
    amount: 'Quanto, desta maneira?',
    payment: (at: number) => `${at}.º pagamento`,
    dropPayment: (at: number) => `Tirar o ${at}.º pagamento`,
    twoWays: 'Pagou de mais do que uma maneira',
    otherWay: 'Outra, como MB WAY',
    whichWay: 'Qual?',
    /** What SAF-T calls each one, in words that people use (Portaria n.º 302/2016, annex I, 4.4.4.10.1). */
    mechanisms: {
      TB: 'Transferência ou débito direto',
      MB: 'Referência Multibanco',
      CD: 'Cartão de débito',
      CC: 'Cartão de crédito',
      NU: 'Dinheiro',
      OU: 'MB WAY, ou uma que não está aqui',
      CH: 'Cheque',
      CO: 'Cheque ou cartão-oferta',
      TR: 'Vales de refeição e outros títulos',
      DE: 'Dinheiro eletrónico, como o de um cartão de pontos',
      CS: 'Acerto de contas com o cliente',
      LC: 'Letra',
      CI: 'Crédito documentário internacional',
      PR: 'Troca de bens',
    } satisfies Record<PaymentMechanism, string>,
    alsoPaid: 'O mesmo dinheiro pagou mais alguma?',
    other: (number: string, outstanding: Decimal) => `${number}, com ${f.euros(outstanding)} sem recibo`,
    onlySome: (many: number) => `Só aparecem as ${many} mais antigas. Para as outras, faça depois outro recibo.`,
    tooLong: 'Não cabe tudo num só recibo',
    tooLongText: 'Tire alguns documentos deste, e faça a seguir outro recibo com eles. Escreva em cada um só o dinheiro que lhe toca.',
    summary: 'O que vai no recibo',
    fillIn: 'Responda ao que falta, e as contas aparecem aqui.',
    /** While they write an amount that changes what the page asks. */
    whenDone: 'As contas aparecem aqui quando acabar de escrever o valor.',
    /** They pressed the button before these amounts were there to be seen, almost always with something that they had just written. */
    lookFirst: 'O recibo ainda não foi emitido: as contas acabaram de mudar. Confira-as e carregue outra vez.',
    stays: (number: string) => `Ainda sem recibo em ${number}`,
    cameIn: 'Entrou',
    total: 'Fica pago',
    dated: (day: Day) => `O recibo sai com a data de hoje, ${f.day(day)}.`,
    issue: 'Emitir recibo de teste',
    forever: 'Um recibo emitido já não se muda. Se tiver um engano, anula-se e faz-se outro.',
    changed: 'Entretanto, alguma coisa mudou nestes documentos',
    wasOld: 'O que tinha escrito sobre este pagamento era de antes disso, e já não conta. Alguém pode ter registado este mesmo dinheiro. Veja, em cada documento, os recibos que há agora, e escreva só o que ainda não tem recibo.',
    /** `mayBeOut`: someone asked for this receipt, and nobody knows what came of it. */
    changedText: (mayBeOut: boolean) =>
      `${mayBeOut ? '' : 'Nada foi emitido. '}Alguém pode ter registado este mesmo dinheiro. Veja, em cada documento, os recibos que há agora e o que falta, e marque que viu.`,
    /** The box of each document: it changed since they began, or one of its receipts is of the same amount. */
    seen: {
      changed: 'Já vi, e este dinheiro ainda não tem recibo.',
      same: 'Vi os recibos que já existem, e este é de outro dinheiro',
    },
    gone: (numbers: string[]) => `${f.list(numbers)} já não ${numbers.length === 1 ? 'está' : 'estão'} à espera de recibo, e ${numbers.length === 1 ? 'saiu' : 'saíram'} daqui.`,
    /** Instead of the questions, when it happens with the page open. */
    meanwhile: (mayBeOut: boolean) =>
      `Entretanto, alguém registou o que faltava ou anulou o documento.${mayBeOut ? '' : ' O que escreveu aqui não saiu em nenhum recibo.'}`,
    nothing: (many: number) => `${many === 1 ? 'Neste documento' : 'Nestes documentos'}, nada está à espera de recibo.`,
    silence: 'A resposta está a demorar. Estamos a perguntar outra vez por este mesmo recibo. Não feche a página.',
    unknown: 'Não sabemos se o recibo foi emitido',
    unknownText: (login: string, isLater: boolean) =>
      `${isLater ? 'Depois de resolvido, carregue' : 'Carregue'} outra vez em «Emitir». Se já saiu, aparece o mesmo recibo, e nunca um segundo. ${isLater ? '' : `Se não, sai em nome de ${login}. `}Não registe este pagamento noutra página.`,
    unknownOutdated: 'Esta página está desatualizada. Recarregue-a, e procuramos logo o recibo. Não registe o pagamento noutra página.',
    wasTried: (login: string, isOver: boolean) =>
      `Alguém já carregou em «Emitir» neste recibo. ${isOver ? `Escreva-o outra vez: se já existir, aparece esse, e nunca um segundo. Se não, sai em nome de ${login}.` : 'Pode estar a sair agora. Espere um pouco antes de o escrever outra vez.'}`,
    /** The page couldn't be read, and whoever loads it again may have asked for the receipt. */
    unread: 'Se já carregou em «Emitir», o recibo pode ter saído: não registe este pagamento noutra página.',
    unavailable: 'Esta empresa não abre, e nada foi emitido. Tentar outra vez não resolve: avise quem gere este programa. O que escreveu só está nesta página.',
    wrong: {
      empty: 'Falta preencher.',
      choose: 'Escolha uma resposta.',
      not_a_number: 'Não percebemos este número. Um exemplo: 12,50.',
      too_many_places: 'Tem casas decimais a mais.',
      too_big: 'Não cabe aqui um número tão grande.',
      day: 'Não percebemos esta data. Um exemplo: 27/01/2027.',
      sure: 'Confirme primeiro que é mesmo esta lei.',
    } satisfies Record<WrongWhy, string>,
    cannot: {
      reader: 'O seu acesso é só de consulta. Quem regista pagamentos é a empresa.',
      cancelled: 'Este documento foi anulado, e por isso não leva recibos.',
      cash_vat: 'Em IVA de caixa, cada pagamento obriga a recibo. Este programa ainda não o faz: fale com o contabilista.',
    },
    withoutSeries: 'Sem ela não se pode registar este pagamento.',
  },

  /**
   * Everything that the screens say about tax that a customer keeps, in one place, to be read next to the law. What each
   * text has to say, and its source, is in docs/contrato.md ("Recibos") and in docs/duvidas-at.md (5.14 and 5.18 to 5.20).
   */
  /** In a receipt and in an invoice-receipt, so these never say which. */
  withholding: {
    /** Only if less came in than what was missing. */
    ask: 'Entrou menos do que falta. O cliente descontou-lhe imposto (retenção na fonte)?',
    otherLawThen: 'Este valor foi escrito com outra razão. Confirme se é mesmo o que ficou retido por esta.',
    sameAmount: 'O valor é este',
    /** Código do IRS, article 101(1). */
    who: 'Só retém quem tem contabilidade organizada, como uma empresa. Um particular não retém.',
    answers: { no: 'Não. O resto ainda falta receber', yes: 'Sim', waived: 'Não, porque tenho dispensa' },
    /** When it all came in, and there is nothing to ask. */
    waives: 'Tenho dispensa de retenção',
    /** Before anyone marks it. The program only knows the NIF, and not what they do (Código do IRS, article 101-B(1)(a) and (b), and (2)). */
    waivesHint: [
      'Só para quem trabalha por conta própria ou recebe rendas, e prevê receber no ano menos do que o limite da isenção de IVA. Não serve para comissões.',
      'Também para despesas com documento, pagas a terceiros por conta deste cliente.',
      'Se marcar, o documento leva a frase que a lei manda: «Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.»',
    ],
    /** Once it's marked, after the ones above. Here there is no «Não» to choose. */
    waivesMore: [WAIVER_LIMIT, 'Se só não houve retenção por dar menos de 25\u00a0euros, desmarque.'],
    /** Below the answer, when it's yes and before the laws. Código do IRS, articles 4(1), 101 and 101-B(1)(d), and Código do IRC, article 97(1)(j). */
    before: [
      'Em regra, não há retenção na venda de bens, nem em transportes, construção, alojamento ou restauração.',
      // Not in stamp duty, nor when what is withheld is final, as with many who don't live here.
      'Em regra, se a retenção de IRS ou IRC desse menos de 25\u00a0euros, não se faz. Nesse caso, escolha «Não», e o documento não diz nada sobre isto.',
      // Our doubt 5.20: whether they count by invoice, by receipt or by payment.
      'Não é certo se esses 25\u00a0euros se contam em cada fatura ou no pagamento todo. Se pagou várias faturas juntas, siga o que o cliente reteve.',
    ],
    /** When there is a waiver. Código do IRS, article 101-B, numbers 1 to 3. */
    waiver: [
      'O documento leva a frase que a lei manda: «Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.»',
      'Serve para despesas com documento, pagas a terceiros por conta deste cliente, e para quem prevê receber neste ano menos do que o limite do artigo 53.º do Código do IVA.',
      'Não serve para comissões por mediar contratos.',
      WAIVER_LIMIT,
      'Se só não houve retenção por dar menos de 25\u00a0euros, escolha antes «Não».',
    ],
    /** The two in one receipt, also in the same invoice: expenses with a waiver, and services without it. */
    also: 'Outra parte não teve retenção, porque tenho dispensa',
    alsoHint: 'Por exemplo, despesas na mesma fatura. O documento leva também a frase da dispensa. Em cima, escreva só o que o cliente reteve: não tem de explicar a diferença.',
    /** Under what came in. */
    withoutIt: (outstanding: Decimal) => `Só o que entrou na conta. Com o que ficou retido, não passa de ${f.euros(outstanding)}.`,
    of: 'De que documento?',
    amount: 'Quanto ficou retido?',
    law: 'Porquê?',
    lawHint: 'A lei vai escrita no documento. A percentagem é a do continente, sobre o valor sem IVA, e na Madeira ou nos Açores pode ser menor. Este programa não faz a conta.',
    /** The ones of who issues come first, by the first digit of the NIF, and the others are never hidden. */
    groups: { IRS: 'Quando quem recebe é uma pessoa (IRS)', IRC: 'Quando quem recebe é uma sociedade (IRC)', IS: 'Imposto do selo' },
    laws: {
      profession: 'Profissão da lista das Finanças, como programar, dar formação ou traduzir, mesmo com CAE',
      services: 'Outros serviços, como cabeleireiro, e o código 1519',
      authorship: 'Direitos de autor ou patentes, de quem os criou',
      rent: 'Renda de um imóvel de uma pessoa (IRS)',
      company_rent: 'Renda de um imóvel de uma sociedade (IRC)',
      company_authorship: 'Direitos de autor ou patentes, da empresa',
      company_board: 'Cargo nos órgãos sociais de outra empresa',
    } satisfies Record<Law, string>,
    usual: (percent: Decimal) => `Em regra, ${f.percent(percent)}`,
    otherLaw: 'Outra razão',
    /** In stamp duty there is no law to write, only the code of the item (Portaria n.º 302/2016, annex I, 4.4.4.16.2). */
    insurance: 'Comissões de mediação de seguros, menos Vida (verba 22.2)',
    otherItem: 'Outra verba do imposto do selo',
    item: 'Código da verba',
    itemHint: 'Só o número, como 22.2. Está na Tabela Geral do Imposto do Selo, e quem lhe reteve o imposto sabe qual é.',
    notAnItem: 'Isto não é o código de uma verba. Escreva só o número dela, com pontos, como 22.2.',
    stampHint: 'A verba vai escrita no documento. Este programa não faz a conta.',
    /** What the paper says too: the code alone means nothing. */
    reason: (kind: WithholdingKind, description: string) => (kind === 'IS' ? `verba ${description}` : description),
    /** A company that chooses a law of the IRS (docs/duvidas-at.md, 5.19). */
    notForCompanies: {
      title: 'Esta lei é para pessoas, e o NIF desta empresa parece ser de uma sociedade',
      text: 'Em regra, ninguém retém imposto nos serviços que uma sociedade presta. Se o cliente reteve, confirme com o seu contabilista antes de emitir.',
      sure: 'Confirmei, e é mesmo esta',
    },
    words: 'Que artigo da lei?',
    wordsHint: 'Como deve aparecer no documento. O contabilista do cliente sabe qual é.',
    more: 'Ficou outra parte retida, por outra razão',
    drop: (at: number) => `Tirar a ${at}.ª retenção`,
    /** In the sums before issuing, and in the receipt. */
    kept: (kind: WithholdingKind) => (kind === 'IS' ? 'Imposto do selo retido' : `${kind} retido`),
    /** Before the number of the invoice, in a receipt of more than one. */
    keptOf: 'na',
    cameIn: (received: Decimal) => `Entraram ${f.euros(received)}. O resto ficou retido pelo cliente. Este recibo não prova que ele o entregou às Finanças.`,
    /** The words of the law, as they come in the receipt (Código do IRS, article 101-B(2)). */
    waived: 'Sem retenção, nos termos do n.º 1 do artigo 101.º-B do Código do IRS.',
  },

  receipt: {
    label: 'Recibo',
    title: (number: string) => `Recibo de teste ${number}`,
    issued: (number: string) => `Recibo de teste ${number} emitido`,
    alreadyIssued: (user: string | null) => (user ? `Este pagamento já tinha recibo, emitido por ${user}. É este.` : 'Este pagamento já tinha recibo. É este.'),
    byOtherText: 'Outra pessoa emitiu este mesmo recibo antes de si. Só há um, e saiu em nome dela.',
    cancelled: 'Recibo anulado',
    settled: 'Pago',
    paid: 'Documentos pagos',
    gone: 'Este recibo não existe',
  },

  cancelReceipt: {
    /** Crediting it all would undo an invoice that is right. */
    kept: 'Peça-lhe que o devolva ou apague, e depois anule. Se não der, fale com o contabilista. Não credite a fatura por isto.',
    open: 'Anular recibo',
    title: (number: string) => `Anular ${number}`,
    toReceipt: 'Voltar ao recibo',
    reader: 'O seu acesso é só de consulta. Para anular este recibo, fale com a empresa.',
    whys: {
      bounced: { name: 'O dinheiro afinal não entrou', more: 'O cheque ou o débito voltou para trás. Anula-se.' },
      wrong: { name: 'Tem um engano', more: 'No valor, no dia, na maneira de pagar ou no documento. Anula-se, e faz-se o certo.' },
      repeated: { name: 'Está repetido', more: 'Já havia outro recibo deste dinheiro. Anula-se.' },
      returned: { name: 'Dei o dinheiro de volta', more: 'O recibo está certo. O que muda é a fatura.' },
    } satisfies Record<WhyNot, { name: string; more: string }>,
    reasons: {
      bounced: ['Pagamento devolvido pelo banco', 'O dinheiro não chegou'],
      wrong: ['Valor errado', 'Data errada', 'Fatura errada', 'Forma de pagamento errada'],
      repeated: ['Recibo repetido'],
    },
    returned: {
      text: 'Recebeu mesmo este dinheiro, e o recibo diz isso. Não se anula. Se o cliente devolveu alguma coisa ou lhe fez um desconto, corrija a fatura:',
    },
    ends: (number: string) => `${number} deixa de contar. Não se pode voltar atrás.`,
    vat: 'O IVA não muda: vem da fatura, e não do recibo.',
    again: 'O dinheiro não se mexe. Volta a ficar por receber:',
    wasRepeated: 'Estava repetido: o recibo certo deste dinheiro é o outro, e não falta fazer nenhum.',
    /** Of the page of a receipt that was cancelled. */
    right: 'Algum destes documentos foi mesmo pago?',
    rightText: 'Se foi, falta o recibo certo. Escolha quais.',
    rightOne: 'Se foi mesmo pago, falta o recibo certo.',
    register: 'Registar o pagamento certo',
  },

  outstanding: {
    title: 'Falta recibo',
    text: 'Faturas e notas de débito com algum valor sem recibo. Algumas já podem estar pagas: nesse caso, falta só registar o pagamento.',
    credited: 'Creditado depois de pago',
    creditedText: 'O que se creditou em faturas já pagas. Se ainda não devolveu o dinheiro, devolva-o. A fatura continua nesta lista, porque este programa não sabe se ele já voltou.',
    /** Who has to give one: docs/fontes-da-lei.md, and our reading for companies in docs/duvidas-at.md. */
    duty: {
      person: 'Por conta própria, passe sempre recibo do que recebe.',
      company: 'Uma sociedade só tem de passar recibo se o cliente o pedir, ou se estiver em IVA de caixa.',
      both: 'Por conta própria, passe sempre recibo do que recebe. Uma sociedade só tem de o passar se o cliente o pedir, ou se estiver em IVA de caixa.',
    },
    which: 'Qual das listas',
    only: (name: string) => `Só de ${stop(name)}`,
    everyone: 'Ver todos os clientes',
    none: 'Nada está à espera de recibo.',
    noneOfOne: 'Deste cliente, nada está à espera de recibo.',
    noneCreditedOfOne: 'Deste cliente, nada foi creditado depois de pago.',
    noneCredited: 'Nada foi creditado depois de pago.',
    of: (total: Decimal) => `de ${f.euros(total)}`,
    wasCredited: (amount: Decimal) => `${f.euros(amount)} creditados`,
    wasSettled: (amount: Decimal) => `${f.euros(amount)} já pagos`,
    cashVat: 'em IVA de caixa, que ainda não tem recibos aqui',
  },

  /** docs/contrato.md, "Exportar o SAF-T". Until when and how it's delivered comes with the certificate. */
  saft: {
    title: 'Ficheiro para a AT (SAF-T)',
    /** What it's for comes first. While there is no certificate there is nothing to do with it. */
    what: (isTraining: boolean) => `É com ele que se comunicam as faturas às Finanças.${isTraining ? ' Este é de teste: não tem de fazer nada com ele.' : ''}`,
    has: 'Leva todos os documentos e recibos de um mês ou de um ano, com os dados dos clientes. Não se pode deixar nada de fora.',
    period: 'De que período?',
    lastMonth: (month: number) => `O mês passado, ${f.month(month, true)}`,
    others: { month: 'Outro mês', year: 'Um ano inteiro' },
    /** Portaria n.º 302/2016, annex I, 1(c) and 1(i). */
    inspection: 'Numa inspeção, a AT pede o ano inteiro.',
    which: { month: 'Que mês?', year: 'Que ano?' },
    missing: { period: 'Escolha uma resposta.', month: 'Escolha o mês.', year: 'Escolha o ano.' },
    monthRunning: 'Este mês ainda não acabou. O ficheiro só leva os documentos até hoje. Para o comunicar, espere pelo fim do mês.',
    yearRunning: 'Este ano ainda não acabou. O ficheiro só leva os documentos até hoje.',
    /** While there is no certificate. It's always there, and not in a window that closes. */
    onlyTest: 'Só para desenvolver, com dados inventados.',
    onlyTestText: 'Não o entregue à AT nem ao contabilista. Os documentos não são faturas.',
    /** With one. */
    private: 'Leva os dados de todos os seus clientes.',
    privateText: 'Em vez de o enviar por email, convide o contabilista.',
    make: 'Fazer o ficheiro',
    making: 'A fazer o ficheiro…',
    slow: 'Um ano com muitos documentos pode demorar quase um minuto.',
    waits: {
      turn: 'Ainda está a acabar outro ficheiro, ou o servidor está ocupado. O seu começa a seguir, sem ter de carregar outra vez.',
      network: 'O ficheiro está pronto, mas falhou a ligação. Não feche esta página: guarda-se sozinho quando ela voltar.',
    },
    changed: 'Entretanto mudou o mês. Confirme o período antes de pedir o ficheiro.',
    got: (name: string) => `Descarregou ${name}. Este programa não guarda nenhuma cópia.`,
    lost: 'O ficheiro não chegou inteiro. Peça-o outra vez: pode pedi-lo as vezes que precisar.',
    notAllowed: 'Este ficheiro leva os dados de todos os clientes, e quem passa faturas não precisa dele. Peça-o a um administrador da empresa.',
    /** It isn't something that goes away by trying again. */
    stopped: 'Este ficheiro não se pode fazer',
    stoppedText: 'Um documento já emitido foi alterado, e o ficheiro não seria verdadeiro. Não vale a pena repetir. Avise já quem lhe instalou ou aloja este programa, e o contabilista, por causa dos prazos.',
  },

  roles,
  moment: (day: Day, hour: string) => `${f.day(day)}, às ${hour}`,

  /** docs/contrato.md, "Pessoas". */
  people: {
    title: 'Pessoas da empresa',
    invite: 'Convidar',
    notAllowed: 'Só quem administra a empresa vê e convida pessoas. Peça-o a um administrador.',
    you: '(a sua conta)',
    cannotSignIn: 'ainda não consegue entrar',
    cameIn: (day: Day, withYear: boolean, by: 'me' | { code: string } | null) =>
      `Entrou a ${withYear ? f.day(day) : f.dayAndMonth(day)}${by === null ? '' : by === 'me' ? ', por convite seu' : `, por convite de ${by.code}`}.`,
    /** Nobody else could give them another code: `offerRecovery` is only for others, and `reset-access` is of whoever runs the server. */
    alone: 'Mais ninguém administra esta empresa',
    aloneText: 'Se perder a palavra-passe, só quem aloja este programa lha pode repor. Se puder, dê também esse acesso a alguém da sua confiança.',
    invitations: 'Convites por aceitar',
    until: (moment: string) => `o código serve até ${moment}`,
    ended: (moment: string) => `o código deixou de servir a ${moment}, e ninguém o usou`,
    newCode: 'Dar outro código',
    newCodeText: 'O código anterior deixa logo de servir. O novo só aparece uma vez.',
    withdraw: 'Retirar o convite',
    withdrawText: 'O código deixa logo de servir. Faça isto se ele foi parar à pessoa errada, ou se o convite foi um engano.',
    news: {
      withdrawn: (name: string) => `Retirou o convite de ${stop(name)} O código já não serve.`,
      came_in: (name: string) => `${name} já entrou com este convite, e está na lista de cima. Se não devia ter entrado, abra essa pessoa e tire-a da empresa.`,
      gone: (name: string) => `O convite de ${name} já não existe: alguém o retirou. Se ainda o quer, convide outra vez.`,
      changed: (name: string) => `Entretanto, alguém mudou o convite de ${stop(name)} Está aqui como ficou.`,
    },
    hasAnother: 'Mas esta pessoa tem outro convite, feito entretanto.',
    /** Asking again does no harm in both. */
    lost: {
      code: 'O servidor não respondeu. Carregue outra vez: recebe outro código, e o anterior deixa de servir.',
      withdraw: 'O servidor não respondeu, e o código ainda pode servir. Carregue outra vez.',
    },
    left: 'Já saíram',
    leftText: 'O código de utilizador fica, porque nunca mais pode ser de outra pessoa.',
  },
  invite: {
    title: 'Convidar uma pessoa',
    isAccountant: 'É o contabilista?',
    accountant: 'Sim, ou alguém que só precisa de consultar',
    issues: 'Não, vai passar faturas',
    /** An administrator is the one who can cancel and who sees this page. */
    manages: 'Também pode anular faturas e gerir pessoas?',
    yes: 'Sim',
    no: 'Não',
    can: {
      reader: 'Vê toda a faturação, descarrega os PDF e faz o ficheiro SAF-T. Não emite nem muda nada: um documento emitido em nome da empresa não se desfaz.',
      member: 'Emite faturas e notas, e regista o que os clientes pagam. Vê toda a faturação da empresa, e não só a sua.',
      admin: 'Pode fazer tudo. Também pode tirar qualquer pessoa da empresa, incluindo quem lhe deu este acesso.',
    },
    name: 'Nome da pessoa',
    code: 'Código de utilizador',
    codeHint: 'Já está preenchido, e pode ficar assim. Vai em cada documento que esta pessoa emitir, para se saber quem foi. Depois de convidar, não se muda.',
    submit: 'Convidar',
    working: 'A convidar…',
    missing: { answer: 'Escolha uma resposta.', name: 'Escreva o nome da pessoa.', user_code: 'Escreva um código, como «rita».' },
    /** It only asks: two people can have the same name. */
    same: (code: string) => `Já há alguém com este nome na empresa, com o código ${code}. Se é a mesma pessoa, não precisa de outro convite.`,
    sameInvited: (code: string) => `Já há um convite por aceitar com este nome, com o código ${code}. Se é a mesma pessoa, peça outro código na lista, em vez de a convidar duas vezes.`,
    cameBack: (code: string) => `Já esteve na empresa alguém com este nome, com o código ${code}. Se é a mesma pessoa, convide-a, e ela entra com o nome e a palavra-passe que tinha.`,
    gone: 'O código já não está nesta página. Carregue outra vez em «Convidar», sem mudar nada: recebe outro, e o anterior deixa de servir.',
    lost: 'O servidor não respondeu, e o convite pode já existir. Carregue outra vez em «Convidar», sem mudar nada: recebe outro código, e o anterior deixa de servir.',
  },
  /** docs/contrato.md, "Dados da empresa". */
  data: {
    title: 'Dados da empresa',
    onlyAdmin: 'Só um administrador muda estes dados.',
    correct: 'Corrigir',
    fill: 'Preencher',
    save: 'Gravar',
    working: 'A gravar…',
    blank: 'Por preencher',
    unanswered: 'Por responder',
    saved: 'Ficou gravado.',
    savedName: {
      documents: 'Os documentos já emitidos não mudam. Os rascunhos também ficam como estão.',
      training: 'Nos documentos de formação os dados novos não aparecem, porque o cabeçalho deles é de quem faz o programa.',
      finance: 'Esta mudança só fica no programa. Pode ter de a comunicar também às Finanças, e há prazos. Confirme com o seu contabilista.',
    },
    behind: 'Ficou gravado, mas não conseguimos ler como ficou. O que está em baixo é de antes.',
    /** Asking for the same twice does no harm. */
    lost: 'O servidor não respondeu, e não sabemos se ficou gravado. Tente outra vez: repetir não faz mal.',
    changed: 'Entretanto, alguém mudou isto. Está aqui como ficou.',
    changedHere: 'Alguém mudou estes dados entretanto. O que tem agora:',
    keepTheirs: 'Ficar com o que lá está',
    notSaved: (button: string) => `O que escreveu não se gravou. Se é o que está certo, carregue outra vez em «${button}».`,
    missing: 'Falta preencher isto.',
    confirm: 'Confirme aqui, ou corrija o que está em cima.',

    name: {
      title: 'Nome e morada',
      name: 'Nome',
      nif: 'NIF',
      nifHint: 'Não se muda: outro NIF é outra empresa.',
      address: 'Morada',
      addressHint: 'Numa sociedade, é a da sede.',
      postalCode: 'Código postal',
      city: 'Localidade',
      zone: 'Hora',
      zones: { 'Europe/Lisbon': 'Continente', 'Atlantic/Madeira': 'Madeira', 'Atlantic/Azores': 'Açores' } as Record<string, string>,
      hourOf: { 'Europe/Lisbon': 'Hora do continente', 'Atlantic/Madeira': 'Hora da Madeira', 'Atlantic/Azores': 'Hora dos Açores' } as Record<string, string>,
      /** Only the Azores have another hour. */
      zoneBack: 'Nos Açores é menos uma hora. Perto da meia-noite, o dia de um rascunho pode mudar, e na mesma série a hora de uma fatura nova pode ser anterior à da última.',
      zoneAhead: 'É mais uma hora do que nos Açores. Perto da meia-noite, o dia de um rascunho pode mudar.',
      zoneVat: (zone: string) =>
        `O IVA do que já está escrito não muda. Nos artigos que um cliente ainda não comprou, passamos a propor as taxas ${zone === 'Europe/Lisbon' ? 'do continente' : zone === 'Atlantic/Madeira' ? 'da Madeira' : 'dos Açores'}.`,
      zoneSure: 'Percebi, e quero mudar a hora',
    },
    odd: (name: string) => `O nome «${name}» parece o de uma sociedade, mas o tipo é nome individual. Um deles deve estar errado.`,
    oddSure: 'Vi os dois, e estão certos',

    kind: {
      title: 'Tipo de empresa',
      label: 'Que tipo de empresa é?',
      noKind: 'Diga que tipo de empresa é, para sabermos o que a lei quer nas faturas. Pode emitir na mesma, enquanto não responder.',
      kinds: {
        sole_trader: { label: 'Trabalho em nome individual', sub: 'Também quem passa recibos verdes' },
        limited_by_quotas: { label: 'Sociedade por quotas (Lda.)', sub: 'Também unipessoal' },
        limited_by_shares: { label: 'Sociedade anónima (S.A.)' },
        general_partnership: { label: 'Sociedade em nome coletivo' },
        limited_partnership: { label: 'Sociedade em comandita simples' },
        partnership_by_shares: { label: 'Sociedade em comandita por ações' },
        individual_establishment: { label: 'Estabelecimento individual de responsabilidade limitada' },
        cooperative: { label: 'Cooperativa' },
        foreign_branch: { label: 'Sucursal de uma sociedade de outro país' },
        other_entity: { label: 'Outra entidade', sub: 'Por exemplo, uma associação' },
      } as Record<CompanyKind, { label: string; sub?: string }>,
      alone: 'Trabalha em nome individual',
      nothing: 'Não falta preencher nada.',
      law: 'A lei quer estes dados nas faturas de uma sociedade. Pode emitir na mesma, enquanto não os tem.',

      registry: 'Conservatória do registo comercial',
      registryIfAny: 'Conservatória do registo comercial (se tiver)',
      registryIfAnyHint: 'Só se estiver no registo comercial. Se não sabe, deixe em branco.',
      certificate: 'Está na certidão permanente da empresa.',
      certificateOfBranch: 'Está na certidão permanente da sucursal.',
      capital: 'Capital social',
      capitalIfAny: 'Capital social (se o quiser nas faturas)',
      zero: 'O capital social não pode ser zero. Se não o sabe, deixe-o em branco.',
      isAllPaid: 'Os sócios já o pagaram todo?',
      paidAgain: 'Mudou o capital. Responda outra vez.',
      allPaid: 'Sim',
      partPaid: 'Ainda falta uma parte',
      dontKnowPaid: (hasEquity: boolean) =>
        `Se não sabe, deixe o capital em branco e pergunte ao contabilista. ${hasEquity ? 'A resposta sobre o capital próprio também não se grava, e o resto fica.' : 'O resto fica gravado.'}`,
      paidIn: 'Quanto já pagaram?',
      equity: 'No último balanço aprovado, o capital próprio passava de metade do capital social?',
      above: 'Sim, passava de metade',
      low: 'Não, era metade ou menos',
      dontKnow: 'Ainda não sei, ou ainda não há balanço',
      equityHint: 'Só aparece nas faturas se for metade ou menos. É a lei que o manda.',
      equityAgain: 'Mudou o capital, e a pergunta é sobre metade dele. Responda outra vez. Também pode dizer que ainda não sabe.',
      howMuch: 'Quanto era o capital próprio?',
      howMuchHint: 'Se era negativo, escreva o sinal menos.',
      liquidation: 'A empresa está em liquidação',
      liquidationOfBranch: 'A sucursal está em liquidação',
      origin: 'A sociedade, no país dela',
      originKind: 'Tipo de sociedade',
      originKindHint: 'Como lá se escreve, por exemplo «S.L.».',
      seat: 'Sede',
      seatHint: 'A morada da sucursal é a da empresa, e não esta.',
      originRegistry: 'Onde está registada',
      originNumber: 'Número do registo',

      facts: {
        registry: 'Conservatória',
        capital: 'Capital social',
        allPaid: (capital: Decimal) => `${f.euros(capital)}, todo pago`,
        partPaid: (capital: Decimal, paid: Decimal) => `${f.euros(capital)}, com ${f.euros(paid)} já pagos`,
        equity: 'Capital próprio',
        above: 'Passa de metade do capital social',
        /** Whoever has no balance yet, whoever doesn't know and whoever never answered have the same. */
        notYet: 'Ainda sem balanço, ou por saber',
        low: (amount: Decimal) => `${f.euros(amount)}, metade do capital social ou menos`,
        state: 'Situação',
        liquidation: 'Em liquidação',
        origin: 'Sociedade de origem',
      },
      /** The answer is of another balance, and until someone says otherwise it still counts. */
      due: {
        above: 'Esta resposta sobre o capital próprio é de um balanço anterior. No último que foi aprovado, continua a passar de metade do capital social?',
        low: (amount: Decimal) => `Esta resposta sobre o capital próprio é de um balanço anterior. No último que foi aprovado, continua a ser de ${f.euros(amount)}?`,
        same: 'Sim, continua',
        other: 'Mudou, ou ainda não sei',
      },
    },

    registrations: {
      title: 'Licenças e registos',
      ask: 'Há atividades que têm de mostrar um número nas faturas. Por exemplo, obras, alojamento local, ou quem embala o que vende.',
      noneButton: 'Não tenho nenhum',
      none: 'Não tem nenhum.',
      addOne: 'Juntar um',
      addAnother: 'Juntar outro',
      most: (count: number) => `Tem ${count}, que é o máximo.`,
      newer: 'Registo que esta versão não conhece',
      newerText: 'Foi gravado por uma versão mais nova do programa. Fica como está, e aqui não se muda nem se retira.',
      remove: 'Retirar',
      removeText: 'Este número deixa de sair nas faturas novas. As que já emitiu ficam como estão.',
      keep: 'Deixar ficar',
      removed: 'Retirado.',
      add: 'Juntar uma licença ou um registo',
      change: 'Corrigir uma licença ou um registo',
      addButton: 'Juntar',
      trade: 'Para que atividade?',
      trades: {
        construction: 'Obras',
        local_lodging: 'Alojamento local',
        producer: 'Produtor de embalagens, pilhas e outros resíduos',
        real_estate: 'Mediação imobiliária',
        travel_agency: 'Agência de viagens',
        tourist_activities: 'Animação turística',
        private_security: 'Segurança privada',
        freight_forwarder: 'Transitário',
        other: 'Outra',
      } as Record<Trade, string>,
      producerHint: 'Também o é quem embala o que vende, e quem traz de fora do país o que é o primeiro a vender cá, mesmo sem fabricar nada.',
      producerOf: 'De quê?',
      products: {
        packaging: { label: 'Embalagens' },
        electrical_equipment: { label: 'Equipamentos elétricos e eletrónicos' },
        batteries: { label: 'Pilhas e baterias' },
        tyres: { label: 'Pneus' },
        oils: { label: 'Óleos' },
        vehicles: { label: 'Veículos' },
        fishing_gear: { label: 'Artes de pesca' },
        tobacco: { label: 'Produtos do tabaco' },
        plastic_cups: { label: 'Copos de plástico' },
        wet_wipes: { label: 'Toalhetes' },
        balloons: { label: 'Balões' },
        furniture: { label: 'Mobílias e colchões' },
        self_care: { label: 'Autocuidados de saúde', sub: 'Este registo ainda não abriu. Só se já tiver o número.' },
      } as Record<ProducerOf, { label: string; sub?: string }>,
      producerNumber: 'Número de registo de produtor',
      producerNumberHint: 'Cada tipo tem o seu número. Junte um de cada vez.',
      lodging: 'Nome do estabelecimento',
      lodgingHint: 'O que está no registo do estabelecimento. Se tem vários, junte um de cada vez.',
      otherName: 'Que licença ou registo é?',
      otherNameHint: 'Sai assim nas faturas, seguido do número.',
      number: 'Número',
      missing: { trade: 'Escolha a atividade.', of: 'Falta preencher isto.', number: 'Escreva o número.' },
      producer: (of: string) => `Produtor: ${inside(of)}`,
    },

    paper: {
      title: 'Como vai sair nas faturas',
      text: 'As faturas da sua empresa vão levar estas linhas. Os documentos de formação não as têm, porque não são faturas.',
    },
  },
  /** docs/contrato.md, "Uma fatura no lugar de outra". */
  replace: {
    title: 'A fatura certa, no lugar desta',
    withoutSeries: 'Sem ela não se pode trocar a fatura.',
    of: 'No lugar de',
    credited: (note: string) => `A ${note} já creditou tudo. Falta a fatura certa, no lugar de`,
    replacedBy: (number: string) => `No lugar de ${number} saiu a`,
    already: 'Já saiu a fatura certa',
    onlyInvoices: 'Só uma fatura pode ter outra no lugar dela.',
    goesFirst: 'Esta nota creditou a fatura errada, e a que saiu no lugar dela conta com isso. Só se anula depois de anular essa:',
    start: {
      cannotGetIt: 'Não consigo recuperá-lo',
      whatHappens: 'A fatura errada não se anula: sai uma nota de crédito e uma fatura nova.',
      rightOne: 'Passar a fatura certa',
      /** With true notes it isn't cancelled either, also with the original back. */
      onlyCustomer: 'Se só o cliente está errado, pode sair a fatura certa no lugar desta. Se for a data ou o serviço, fale com o seu contabilista.',
    },
    onlyCustomer: 'Só muda o cliente. O que vendeu, os preços e a data ficam como estão.',
    /** docs/base-de-dados.md, the reasons that depend on who buys. */
    otherVat: 'Se o cliente certo for de outro país, ou se a venda passar a ter autoliquidação, como numa obra, o IVA também muda. Pare aqui e fale com o contabilista.',
    isSame: 'Quem recebeu a fatura é o cliente certo?',
    same: { yes: 'É, mas o nome, o NIF ou a morada estão errados ou em falta', no: 'Não, a fatura era para outro' },
    /** A NIF that is in a document doesn't change (`lockedNif`), so it's said before anyone tries. */
    fixRecord: 'Se o NIF da ficha está errado, crie outra com o certo, e não volte a usar a antiga. O resto corrige-se aqui.',
    who: { yes: 'Quem é o cliente?', no: 'Quem é o cliente certo?' },
    sameRecord: 'Esta ficha tem os mesmos dados da fatura errada.',
    reasons: { same: 'Dados do cliente errados', other: 'Cliente errado' },
    reasonHint: 'Vai na nota de crédito, e o cliente lê-o.',
    earlier: {
      label: (number: string, gross: Decimal) => `${number}, de ${f.euros(gross)}: o cliente devolveu alguma coisa ou teve um desconto?`,
      about: (day: Day, reason: string) => `${f.day(day)}, «${reason}»`,
      real: 'Sim',
      undone: 'Não, só servia para corrigir a fatura',
      units: (count: Decimal, unit: string, description: string) => `${f.number(count)} ${unit} de ${description}`,
      cameBack: (units: string[]) => `Esta nota diz que o cliente devolveu ${units.join(', ')}. Não voltaram mesmo?`,
      came: { no: 'Não voltaram', yes: 'Voltaram' },
      thenItCounts: 'Então a nota conta, e a fatura nova não leva o que voltou.',
    },
    cannot: 'A fatura certa ainda não pode sair',
    review: 'Rever',
    ask: { both: 'Emitir estes dois documentos de teste?', one: 'Emitir esta fatura de teste?' },
    issue: { both: 'Emitir a nota e a fatura de teste', one: 'Emitir a fatura de teste' },
    unknown: { both: 'Não sabemos se os dois documentos foram emitidos', one: 'Não sabemos se a fatura foi emitida' },
    unknownText: (login: string, isLater: boolean) =>
      `${isLater ? 'Depois de resolvido, carregue' : 'Carregue'} outra vez em «Emitir». Se já saiu, aparece a mesma fatura, e nunca uma segunda. ${isLater ? '' : `Se não, sai em nome de ${login}. `}Não faça outra fatura nem outra nota desta venda.`,
    wasTried: (login: string, isOver: boolean) =>
      `Alguém já carregou em «Emitir» nesta página. ${isOver ? `Se responder outra vez e carregar em «Emitir», aparece a mesma fatura, e nunca uma segunda. Se ainda não existir, sai em nome de ${login}.` : 'Pode estar a sair agora.'}`,
    silence: 'A resposta está a demorar. Estamos a perguntar outra vez pelos mesmos documentos. Não feche a página.',
    changed: 'Alguma coisa mudou desde que reviu',
    changedText: 'A fatura errada, as notas dela, a ficha do cliente ou o dia. Está aqui como ficou.',
    seen: 'Vi como está agora, e é isto que quero emitir',
    /** The page couldn't be read, and whoever loads it again may have asked for both. */
    unread: 'Se já carregou em «Emitir», os documentos podem ter saído: não os faça noutra página.',
    newNote: 'Saiu entretanto outra nota sobre a fatura errada. Volte atrás e diga o que ela foi.',
    newOne: 'A fatura nova',
    effects: {
      credits: (number: string, gross: Decimal | null) => `Sai uma nota de crédito que tira ${gross === null ? 'tudo o que resta' : f.euros(gross)} a ${number}, que fica toda creditada.`,
      credited: (number: string, note: string) => `${number} já está toda creditada, com a ${note}. Agora sai só a fatura.`,
      toEach: (both: boolean, wrong: string, right: string) => (both ? `A nota é para ${wrong}, e a fatura para ${stop(right)}` : `A fatura é para ${stop(right)}`),
      toTheSame: (both: boolean) => (both ? 'São os dois para o mesmo cliente.' : 'A fatura é para o mesmo cliente.'),
      sale: 'A fatura nova diz que corrige a primeira, e leva a data da venda.',
      vat: 'O IVA continua a ser do período da venda. Confirme com o contabilista como declarar os dois.',
    },
    /** What to say to each one, and never that the note cancels the invoice: it doesn't. */
    next: {
      corrects: 'Saiu no lugar de',
      of: (day: Day) => `, de ${f.day(day)}.`,
      /** Nobody is told to send a test to a customer. */
      title: (isTest: boolean) => (isTest ? 'O que faltaria enviar, se não fosse um teste' : 'Falta enviar'),
      isSame: (number: string) => `Quem recebeu a ${number} é este mesmo cliente?`,
      yes: 'Sim, e estava com os dados errados',
      no: 'Não, a fatura era para outro',
      both: 'Os dois documentos, ao cliente',
      wrong: (name: string) => `A nota de crédito, a ${name}`,
      right: (name: string) => `A fatura nova, a ${name}`,
      toWrong: (number: string, notes: string[]) => `A ${number} não é sua. ${credits(notes)}, e não tem nada a pagar. Se deduziu o IVA, corrija-o. Responda, por favor, a confirmar que recebeu ${theNotes(notes)}.`,
      toRight: 'Esta é a fatura certa da sua compra. Se já pagou, não pague outra vez.',
      toBoth: (number: string, notes: string[], right: string) => `A ${number} tinha os seus dados errados. ${credits(notes)}, e a ${right} é a certa. Se já pagou, não pague outra vez. Se deduziu o IVA da primeira, corrija-o. Responda, por favor, a confirmar que recebeu ${theNotes(notes)} e a ${right}.`,
      then: (atRisk: AtRisk | null) => [
        ...(atRisk === null
          ? []
          : [
              'Guarde uma destas provas: a resposta de quem recebeu a fatura errada a confirmar que recebeu a nota, o duplicado da nota assinado, ou o comprovativo de que lhe devolveu o dinheiro, com o número da nota.',
              withoutProof(atRisk, 'da nota'),
            ]),
        'O IVA continua a ser do período da venda, e não do desta fatura. Confirme com o contabilista como declarar as duas.',
      ],
    },
  },
  person: {
    nobody: 'Esta pessoa não está na lista',
    gone: 'O código já não está nesta página. Se ainda não o entregou, dê outro: o anterior deixa de servir.',
    code: (code: string) => `Código de utilizador: ${code}`,
    /** It can only be whoever is reading, because they administer it. */
    hasToStay: 'Para deixar de o fazer, ou para sair da empresa, dê primeiro este acesso a outra pessoa. A empresa não pode ficar sem ninguém que o tenha.',
    can: 'O que pode fazer',
    losesRole: (isMe: boolean) => (isMe ? 'Os convites que fez e ninguém usou deixam de servir. Deixa também de ver esta página.' : 'Os convites que esta pessoa fez e ninguém usou deixam de servir.'),
    save: 'Gravar',
    saved: 'Ficou gravado, e já vale.',
    meanwhile: (name: string, role: string) => `Entretanto, alguém mudou isto. Agora está assim: ${name}, ${role.toLowerCase()}. O que pediu não ficou feito. Se ainda o quer, carregue outra vez.`,
    left: (name: string) => `${name} já não está na empresa`,
    leftText: 'Já não consegue entrar. O que já descarregou fica com essa pessoa. Para saber o que emitiu, abra cada documento: diz quem o emitiu.',
    here: 'Quem está na empresa',
    hereText: 'Comece por quem administra: pode convidar outras pessoas e tirar qualquer uma. Se houver aqui alguém que não conheça, abra essa pessoa e tire-a já.',
    /** The rest of `known`, which was in the page before. */
    leftKnown: 'Se foi porque outra pessoa pode saber a palavra-passe, peça agora a quem aloja este programa que lhe reponha o acesso. Só depois a convide, com outro código de utilizador.',
    access: {
      title: 'Não consegue entrar, ou a palavra-passe não é segura?',
      what: 'O que aconteceu?',
      happened: { forgot: 'Esqueceu-se da palavra-passe', known: 'Outra pessoa pode sabê-la, ou perdeu o telemóvel', time: 'É altura de a mudar' },
      then: {
        forgot: 'Dê-lhe um código, para escolher outra. Até o usar, nada muda: a palavra-passe antiga e as sessões abertas continuam a servir.',
        time: 'As sessões abertas desta pessoa acabam já. Ela entra com a palavra-passe antiga, e só pode escolher outra.',
      },
      button: { forgot: 'Dar um código', time: 'Pedir outra palavra-passe' },
      /** docs/contrato.md, "Recuperar o acesso ou pedir outra palavra-passe?". */
      knownTitle: 'Um código não chega: quem a sabe continua a poder entrar',
      known: [
        'Tire já esta pessoa da empresa, aqui em baixo.',
        'Veja, na página que se segue, quem está na empresa. Pode haver alguém que não conheça.',
        'Peça a quem aloja este programa que lhe reponha o acesso. A pessoa recebe um código, e escolhe outra palavra-passe.',
        'Convide-a outra vez, com outro código de utilizador. Ela usa o convite com o mesmo nome de entrada e a palavra-passe nova.',
      ],
      lost: {
        forgot: 'O servidor não respondeu. Carregue outra vez: recebe outro código, e o anterior deixa de servir.',
        time: 'O servidor não respondeu, e o pedido pode ter ficado feito. Carregue outra vez: pedir duas vezes não faz mal.',
      },
      asked: 'Ficou pedido. Da próxima vez que entrar, esta pessoa escolhe outra palavra-passe.',
    },
    remove: {
      title: 'Tirar da empresa',
      ask: 'Tirar esta pessoa da empresa',
      askMe: 'Sair desta empresa de vez',
      what: (isMe: boolean, isAdmin: boolean) => [
        isMe ? 'Deixa já de entrar nesta empresa. Para voltar, precisa de um convite.' : 'Deixa já de entrar, mesmo com a sessão aberta. Para voltar, precisa de um convite.',
        ...(isAdmin ? ['Os convites que fez e ninguém usou deixam de servir.'] : []),
        'O que emitiu continua na empresa, com o código de utilizador.',
      ],
      button: (name: string) => `Tirar ${name}`,
      buttonMe: 'Sair da empresa',
      lost: 'O servidor não respondeu, e pode já ter saído. Carregue outra vez: pedir duas vezes não faz mal.',
    },
  },
  /** A code that was just made. It never goes in a message about something that failed. */
  given: {
    title: (name: string) => `Convite para ${name}`,
    onlyNow: 'Este código só aparece agora',
    held: 'O código está pronto, mas falhou a ligação. Fique nesta página: aparece quando ela voltar.',
    onlyFor: 'Entregue-o só a esta pessoa: quem o tiver entra no lugar dela.',
    code: 'Código',
    address: 'Onde se usa',
    works: 'Serve',
    until: (moment: string) => `uma só vez, até ${moment}`,
    toSend: 'Texto para enviar',
    toSendText: 'Leva o endereço e o código, e serve a quem nunca viu este programa.',
    done: 'Já o copiei',
    wrongPerson: 'Se o código for parar à pessoa errada, retire o convite, que fica na lista de pessoas. Se o perder, peça lá outro.',
    recoveryTitle: (name: string) => `Código para ${name}`,
    recoveryWrongPerson: 'Se o código for parar à pessoa errada, peça outro: este deixa de servir. Se alguém já o pode ter usado, tire esta pessoa da empresa e fale com quem aloja este programa.',
    recovery: (it: Letter) =>
      [
        `${it.inviter}, de ${it.company}, deu-lhe um código para escolher outra palavra-passe. Na dúvida, telefone-lhe antes de abrir, para um número que já conheça.`,
        [`1. Abra ${it.address}`, `2. Escreva o código: ${it.code}`, '3. Escolha outra palavra-passe, com 15 caracteres ou mais. O nome com que entra aparece nessa página.'].join('\n'),
        `O código serve uma só vez, até ${it.until}. Ao usá-lo, acabam as sessões que tiver abertas. Se já não funcionar, peça outro a quem lho deu. Não o mostre a mais ninguém.`,
        ...(it.isTraining ? [ONLY_TEST] : []),
      ].join('\n\n'),
    letter: (it: Letter) =>
      [
        `${it.inviter}, de ${it.company}, deu-lhe acesso ao programa onde a empresa passa as faturas. Na dúvida, telefone-lhe antes de abrir, para um número que já conheça.`,
        [
          `1. Abra ${it.address} no computador ou no telemóvel. Não é preciso instalar nada.`,
          `2. Escreva o código: ${it.code}`,
          '3. Invente um nome para entrar e uma palavra-passe com 15 caracteres ou mais. Quatro palavras ao acaso são uma boa escolha. Mais ninguém fica a saber a palavra-passe, nem quem lhe deu o acesso. Se já trabalhou nesta empresa, use o nome e a palavra-passe que tinha.',
          `4. Guarde o endereço: é por ele que volta a entrar. Se trabalha com várias empresas, também pode entrar em ${it.everyCompany}, com o NIF de cada uma. Cada empresa é uma entrada à parte, com a sua própria palavra-passe.`,
        ].join('\n'),
        `O código serve uma só vez, até ${it.until}. Se já não funcionar, peça outro a quem lho deu. Não o mostre a mais ninguém.`,
        ...(it.isReader
          ? ['Vai poder ver os documentos da empresa, descarregar os PDF e fazer o ficheiro SAF-T. Não consegue emitir nem mudar nada. Só tem de ter cuidado com uma coisa: o primeiro PDF que alguém descarrega de cada documento é o original, que é para o cliente. O programa avisa quando ele ainda não saiu. Nesse caso, fale primeiro com a empresa.']
          : []),
        ...(it.isTraining ? [ONLY_TEST] : []),
      ].join('\n\n'),
  },
}

export type Texts = typeof pt

/** The text of a problem that came from a field. `line` is only there if the caller doesn't say it. */
export const fieldText = (it: FieldProblem): string => it.detail
