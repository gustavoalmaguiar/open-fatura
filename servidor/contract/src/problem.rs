// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::types::Warning;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::error::Category;
use serde_path_to_error::Segment;

/// The codes with their HTTP status and what they say to people, in Portuguese (Despacho n.º
/// 8632/2014, 3.2.11). Whoever calls uses the code, which never changes. The text can.
macro_rules! codes {
    ($($(#[$doc:meta])* $name:ident $status:literal $detail:literal,)*) => {
        /// Why the server said no.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(test, derive(ts_rs::TS))]
        #[serde(rename_all = "snake_case")]
        pub enum Code { $($(#[$doc])* $name,)* }

        impl Code {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            pub fn status(self) -> u16 {
                match self { $(Self::$name => $status,)* }
            }

            pub fn detail(self) -> &'static str {
                match self { $(Self::$name => $detail,)* }
            }

            /// Whoever runs the server has to look for this request in the log, so the person gets its number.
            pub fn has_support_id(self) -> bool {
                matches!(self, Self::InternalError | Self::MonthTakesTooLong)
            }
        }
    };
}

codes! {
    /// The body isn't what the contract says: broken JSON, a field that is missing or that nobody
    /// knows, a number instead of text. `errors` says where, but only for the first one. It also
    /// happens in a page that was open before an update.
    InvalidRequest 400 "Esta página está desatualizada. Copie o que escreveu e recarregue-a.",
    /// There is no session, or it ended.
    SignedOut 401 "A sessão terminou. Entre outra vez.",
    /// The entry that the screen says isn't the one of the cookie, even if it's the same person. This request did
    /// nothing. Read the session again, and show who it is before going on (docs/contrato.md).
    OtherEntry 409 "Entretanto, alguém entrou outra vez neste browser. Isto não foi feito. Veja com que nome está antes de continuar.",
    /// It never says which of the two is wrong.
    WrongCredentials 401 "O nome ou a palavra-passe não estão certos. Se escreveu o NIF da empresa, confirme-o também.",
    /// The current one, when changing it.
    WrongPassword 403 "A palavra-passe atual não está certa.",
    /// Someone asked for another password. The session only reads itself, changes the password and
    /// ends.
    MustChangePassword 403 "Antes de continuar, tem de mudar a palavra-passe.",
    /// The role of the person doesn't allow it.
    NotAllowed 403 "Não tem permissão para isto. Peça a um administrador da empresa.",
    /// The request came from another site.
    OtherSite 403 "O pedido veio de outro endereço. Abra o programa no endereço habitual e tente outra vez.",
    /// Also a company that the person isn't in, so that nobody can find out which ones exist.
    NotFound 404 "Não existe, ou já não tem acesso.",
    /// The draft, a record that it has or, without a date, the day. The screen may be showing an old one: read it
    /// again before asking again.
    DraftChanged 409 "Alguma coisa mudou desde que reviu este rascunho: o que lá está, uma ficha ou o dia da fatura. Reveja-o antes de emitir.",
    /// `to_confirm` has the ones that are missing, and `errors` has the text of each one. Ask again with
    /// them in `confirmed`.
    NeedsConfirmation 409 "É preciso confirmar os avisos antes de continuar.",
    SeriesClosed 409 "A série está fechada. Escolha outra.",
    /// The program got its certificate after the series was created, and a series never has documents from before and
    /// after it (Despacho n.º 8632/2014, 2.3.3). No version has a certificate yet, so nobody gets this one.
    SeriesBeforeCertificate 409 "Esta série é de antes do certificado. Peça outra a quem gere o programa.",
    /// A document was changed after it was issued. Nothing can be issued until there is a technical
    /// report (Decreto-Lei n.º 28/2019, article 11(2)(c)). The company still has to invoice, and the text says
    /// how (articles 4-A(1) and 4(4), as we read them: docs/duvidas-at.md, 4.10).
    CompanyStopped 409 "Não se pode emitir nem exportar o SAF-T, porque um documento já emitido foi alterado. Avise quem gere o programa: é preciso um relatório técnico para continuar. Se tiver de faturar entretanto, use o Portal das Finanças ou impressos de uma tipografia autorizada.",
    /// Whoever installed the program gave a new key the number of an old one. Asking again changes nothing.
    KeyReused 409 "Não se pode emitir, porque a chave que assina os documentos tem o número de uma antiga. Avise quem gere o programa: uma chave nova precisa de um número novo.",
    /// The key is from before the program kept which one each version is, and no document proves that it's the
    /// right one. Asking again changes nothing.
    KeyNotProved 409 "Não se pode emitir, porque não há um documento que prove que a chave é a certa. Avise quem gere o programa: pode precisar de uma chave nova, com um número novo.",
    /// This version of the program doesn't say who makes it, and every training document needs that in its
    /// header (Despacho n.º 8632/2014, 1.5). A document that already exists is still given.
    NoProducer 409 "Esta versão do programa é só para desenvolver, e não emite documentos nem exporta o SAF-T, porque não diz quem a produz.",
    /// A newer version of the program issued it, and this one can't tell what its paper says. Nobody changed anything, and
    /// the company goes on. Asking again changes nothing.
    NewerDocument 409 "O documento está guardado, mas esta versão do programa não o consegue imprimir. Avise quem gere o programa: é preciso atualizá-lo.",
    /// Somebody else already signs in to this company with this name.
    LoginTaken 409 "Esse nome de entrada já existe nesta empresa. Se já trabalhou aqui, use a palavra-passe que tinha. Se não, ou se já não se lembra dela, escolha outro nome.",
    /// Someone has or had this user code in the company, and it's never of anybody else (Despacho n.º 8632/2014,
    /// 3.3.6).
    UserCodeTaken 409 "Esse código de utilizador já foi usado nesta empresa. Escolha outro. Se for para alguém que volta, fica com o código que tinha se entrar com o nome e a palavra-passe de antes.",
    /// There is an invitation with this user code that still works, with another name or another role.
    AlreadyInvited 409 "Já há um convite por aceitar com este código de utilizador, com outro nome ou outro papel. Escolha outro código. Se quer corrigir esse convite, retire-o primeiro.",
    /// It can't be withdrawn any more.
    InvitationUsed 409 "Este convite já foi aceite. Procure a pessoa na lista e, se não devia ter entrado, retire-a da empresa.",
    /// Someone who can't sign in doesn't count: `can_sign_in` in the list says who.
    LastAdministrator 409 "A empresa tem de ficar com um administrador que consiga entrar. Escolha outro primeiro.",
    /// A code would let whoever has the session choose a password without knowing the old one.
    CodeForOneself 409 "Para mudar a sua palavra-passe, escreva também a atual. Se a esqueceu, peça um código a outro administrador ou a quem gere esta instalação do programa.",
    /// They are from before the program had names to sign in with.
    NeedsInvitation 409 "Esta pessoa nunca escolheu um nome de entrada. Convide-a, com outro código de utilizador.",
    /// There is already a receipt with this identifier. Asking to issue it, that's only a refusal if what
    /// was sent isn't the same. Read the receipt and show it.
    AlreadyIssued 409 "Este recibo já foi emitido. Se estiver errado, anule-o antes de passar outro.",
    /// What is outstanding in some document isn't what the person saw: there is another receipt, a note, or something was
    /// cancelled. Check again, and show it with the receipts of the document. The person may have been about to write
    /// down the same money.
    ReceiptChanged 409 "Alguma coisa mudou nestes documentos desde que reviu o recibo: outro recibo, uma nota ou uma anulação. Nada foi emitido. Veja o que falta receber antes de continuar.",
    /// There is no empty file, or someone could send it to the AT. A company that issued nothing says so in another
    /// way (Decreto-Lei n.º 198/2012, article 3(9)).
    NothingToExport 409 "Não há documentos neste período, por isso não há ficheiro. Se a empresa não passou mesmo nenhuma fatura durante um mês, nem noutro programa, tem de o dizer à AT no Portal das Finanças, no prazo da comunicação mensal.",
    /// Making the file of a whole year took more than the time there is for it. Almost always the company has many
    /// documents. A file of each month is allowed when the size asks for it (Portaria n.º 302/2016, annex I, 1(i), and AT,
    /// frequently asked question 2740).
    YearTakesTooLong 409 "O ficheiro do ano inteiro demorou demais, e o programa desistiu dele. Em princípio, é por haver muitos documentos. Peça um mês de cada vez: quando é pelo tamanho, a AT aceita um ficheiro por mês. Guarde-os todos, sem os juntar num só.",
    /// Someone already made another invoice in the place of this one, or this identifier was used for something
    /// else. Read the wrong invoice again: `replaced_by` says which one it is. It's only a refusal if what was sent
    /// isn't the same.
    AlreadyReplaced 409 "Já saiu uma fatura no lugar desta. Abra-a antes de continuar.",
    /// What the check showed isn't what would be issued now. Check again and show it.
    ReplacementChanged 409 "Alguma coisa mudou desde que reviu: a fatura, as notas, a ficha do cliente ou o dia. Nada foi emitido. Reveja antes de continuar.",
    /// What would go, or what was already sent, isn't what the person saw. This request sent nothing, and an identifier that
    /// was already used never gets this. Read it again, and show it.
    EmailChanged 409 "Alguma coisa mudou desde que abriu esta mensagem: o documento, o endereço, o texto ou o que já seguiu. Nada foi enviado agora. Veja outra vez antes de enviar.",
    /// With another kind or another code. The first request got here, and its answer was lost.
    SeriesAlreadyCreated 409 "Esta série já foi criada, com outro tipo ou outro código. Veja as séries da empresa antes de criar outra.",
    /// It doesn't come back.
    DraftDeleted 410 "O rascunho foi apagado. Se ainda precisa dele, crie outro.",
    /// It's a document now, with the same identifier.
    DraftIssued 410 "O rascunho já foi emitido. Abra o documento.",
    /// Someone else saved it first, and this request did nothing. Read it again, and ask only about what both
    /// changed (docs/contrato.md). Deleting a draft also gives this one.
    ChangedMeanwhile 412 "Nada se gravou: isto mudou entretanto, noutro separador ou por outra pessoa. Compare as duas versões e tente outra vez.",
    TooLarge 413 "O pedido é demasiado grande. Divida-o em partes.",
    /// `errors` has all of them.
    InvalidDraft 422 "O rascunho ainda não pode ser emitido. Corrija os campos assinalados.",
    /// `errors` has all of them.
    InvalidReceipt 422 "O recibo ainda não pode ser emitido. Corrija os campos assinalados.",
    /// `errors` has all of them. Neither the credit note nor the new invoice was issued.
    InvalidReplacement 422 "A fatura nova ainda não pode ser emitida, e nada saiu. Corrija os campos assinalados.",
    /// `errors` has all of them.
    InvalidFields 422 "Há campos por corrigir.",
    /// It doesn't exist, or hasn't started yet.
    InvalidPeriod 422 "Escolha um ano ou um mês que já tenha começado.",
    /// It doesn't exist, was already used or ran out of time. It never says which.
    InvalidCode 422 "O código não existe, já foi usado, passou do prazo ou é de outra empresa. Abra o endereço que veio com ele. Se não der, peça outro a quem lho deu.",
    /// `If-Match` or `If-None-Match` is missing.
    PreconditionRequired 428 "Esta página não disse que versão estava a alterar. Copie o que escreveu e recarregue-a.",
    /// `retry_after` says how long to wait.
    TooManyAttempts 429 "Demasiadas tentativas. Espere um pouco antes de tentar outra vez.",
    /// Nobody knows if it was done: the server may have lost the database while saving. After asking to
    /// issue, the document may exist (docs/contrato.md). What happened stays in the log of the server.
    InternalError 500 "Algo falhou no servidor, e pode ter ficado feito. Se estava a emitir, repita este mesmo pedido: não crie outro rascunho nem comece outro recibo.",
    /// Something else is changing the same data. This request did nothing, and can be made again. Like
    /// any other refusal, it doesn't prove that an earlier one, whose answer got lost, did nothing.
    TryAgain 503 "O servidor está ocupado, e este pedido não foi feito. Repita-o tal como estava.",
    /// Its database can't be used, and the ones of the others can. Asking again doesn't help: someone has to look at
    /// it. With a NIF this is never said (`SignInByNif`).
    CompanyUnavailable 503 "Esta empresa não está disponível, e tentar outra vez não resolve. Copie o que escreveu: pode não estar gravado. Avise quem gere este programa: o motivo está nos registos. Se tiver de faturar entretanto, use o Portal das Finanças ou impressos de uma tipografia autorizada.",
    /// Postgres waits for another machine to also have each document, and that machine stopped. Nothing is saved until
    /// it comes back, and everything can still be seen. Like `TryAgain`, it says nothing about an earlier request.
    SecondCopyStopped 503 "Este pedido não foi feito. Enquanto a cópia noutra máquina estiver parada, nada se grava, para não se perderem documentos. Avise quem gere este programa e, depois, repita-o tal como estava.",
    /// The file of a single month took too long too. Each file starts by checking every document of the company, so
    /// there is nothing smaller to ask for.
    MonthTakesTooLong 503 "O ficheiro deste mês demorou demais, e o programa desistiu dele. Tente outra vez mais tarde. Se voltar a acontecer, avise quem gere este programa: a empresa pode já ter documentos demais para este servidor.",
    /// Only a new signature can fail like this. This request used no number, and can be made again.
    SigningUnavailable 503 "Não foi possível assinar o documento. Tente outra vez.",
}

/// The names are the ones of `ProblemCode` in the server, and the text says what to do. `{}` is the
/// place of `value`.
macro_rules! field_codes {
    ($($(#[$doc:meta])* $name:ident $detail:literal,)*) => {
        /// What is wrong with a field, or odd.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(test, derive(ts_rs::TS))]
        #[serde(rename_all = "snake_case")]
        pub enum FieldCode { $($(#[$doc])* $name,)* }

        impl FieldCode {
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            const fn text(self) -> &'static str {
                match self { $(Self::$name => $detail,)* }
            }
        }
    };
}

field_codes! {
    Required "Falta preencher.",
    /// Not a decimal, a date, or a code that exists.
    Invalid "O valor não é válido.",
    TooPrecise "O valor tem demasiados algarismos. Tire só as últimas casas decimais, sem arredondar aos cêntimos, e confirme o total.",
    /// `value` is the least that it can have.
    TooShort "Tem de ter pelo menos {} caracteres.",
    TooLong "É demasiado longo. Encurte-o.",
    /// Such as a dash instead of a hyphen, which some keyboards write by themselves.
    InvalidCharacters "Tem caracteres que não pode ter. Escreva-o outra vez, sem o colar. Num NIF, use só letras, algarismos e o hífen normal (-).",
    /// The company has no such series, customer, product, invoice, or line in the invoice.
    NotFound "Já não existe. Escolha outra vez.",
    /// More than 2000.
    TooManyLines "Um documento tem no máximo 2000 linhas. Divida-o em dois.",
    ComesFromInvoice "Numa nota, isto vem da fatura. Deixe em branco.",
    OnlyInNotes "Só as notas de crédito e de débito têm isto. Deixe em branco.",
    /// SAF-T has another customer with this code.
    Reserved "Esse código está reservado. Escolha outro.",
    /// Another record of the company has this code.
    Taken "Esse código já existe. Escolha outro.",
    /// It was in a document (Despacho n.º 8632/2014, 3.3.3 to 3.3.5). `has_documents` in the record
    /// says what can still change. The name of a customer only gets this without a NIF, and one that is
    /// added lets it change. If the name has something that is refused, both have to go together.
    HasDocuments "Já há documentos com este dado, que por isso não pode mudar. Crie outra ficha ou, se for o nome de um cliente, acrescente o NIF e corrija o nome ao mesmo tempo.",
    /// Only when checking a draft. `value` has the characters that the PDF can't write, if that's what is
    /// wrong, and the text doesn't say them (Despacho n.º 8632/2014, 3.3.3).
    LockedNif "O NIF desta ficha tem caracteres que a fatura não pode levar, e já há documentos com ele. Crie outra ficha e escreva o NIF à mão.",
    /// The same for the name of a customer without a NIF (3.3.4).
    LockedName "A fatura não pode levar este nome, e já há documentos com ele. Acrescente o NIF do cliente e corrija o nome ao mesmo tempo. Se não tiver o NIF, crie outra ficha.",
    /// Only a warning.
    NifCheckDigit "Este NIF pode ter um engano. Confirme-o com o cliente.",
    /// Only a warning.
    CustomerWithoutNif "A fatura precisa do NIF se o cliente for empresa ou tiver atividade aberta.",
    /// Only a warning.
    CustomerWithoutAddress "A fatura precisa da morada se o cliente for empresa ou tiver atividade aberta.",
    /// Only a warning, to show under the customer in every sale and never to confirm (Despacho n.º 8632/2014, 3.4.1).
    CustomerWithoutName "Este cliente só tem o NIF, sem nome. Se a fatura for para uma atividade, junte o nome e a morada antes de emitir.",
    /// The name is missing, and `is_taxable_person` is `null`. Only whoever isn't one can go without a name.
    NameUnlessPrivate "Escreva o nome. Se é um particular que só quer o NIF, escolha «Particular».",
    /// Only a warning, in the NIF: a line is only for a taxable person, and `is_taxable_person` is `null`. Whoever works for
    /// themselves has the same NIF, so only the record can say it.
    MayBePrivate "Este NIF é de uma pessoa, e uma linha só pode ficar sem IVA se ela tiver atividade aberta. Pergunte-lhe, e diga-o na ficha do cliente.",
    /// See the one with the same name in `Code`.
    CompanyStopped "Não se pode emitir, porque um documento já emitido foi alterado. Avise quem gere o programa. Se tiver de faturar entretanto, use o Portal das Finanças ou impressos de uma tipografia autorizada.",
    /// See the one with the same name in `Code`.
    NoProducer "Esta versão do programa é só para desenvolver e não emite documentos, porque não diz quem a produz.",
    SeriesClosed "A série está fechada. Escolha outra.",
    SeriesFull "A série já não tem números. Escolha outra.",
    UnsupportedType "Ainda não é possível trabalhar com este tipo de documento. Escolha uma série de faturas.",
    /// A sale in a series of notes, or a note in a series of invoices.
    WrongSeries "Esta série é de outro tipo de documento. Escolha outra.",
    /// Everything, units that come back, and a lower price.
    OnlyInCreditNotes "Devolver unidades ou baixar o preço faz-se numa nota de crédito. Escolha uma série NC.",
    OnlyInDebitNotes "Subir o preço faz-se numa nota de débito. Escolha uma série ND.",
    /// A draft of an invoice was saved as a note, or the other way around.
    OtherDraft "Este rascunho é de outro tipo de documento. Crie um novo.",
    DateTooOld "A data não pode ser anterior a 2000.",
    /// Despacho n.º 8632/2014, 3.2.1 and 3.4.2. `value` is the first day that it can have.
    DateBeforeLast "A série já tem um documento de {}. Escolha esse dia ou um posterior, ou outra série.",
    Negative "Não pode ser negativo.",
    OutOfRange "Tem de estar entre 0 e 100.",
    VatDoesNotMatchCategory "A taxa não corresponde ao tipo de IVA. Escolha outro tipo ou outra taxa.",
    OnlyWithoutVat "Só uma linha sem IVA tem motivo de isenção. Retire-o ou mude o tipo de IVA.",
    NotValidOnDate "Este motivo de isenção não vale nesta data. Escolha outro.",
    MarginScheme "Os regimes da margem de lucro ainda não são suportados.",
    /// Only in the record of a product.
    DependsOnCustomer "Este motivo depende de quem compra, e não do artigo. Escolha-o na linha da fatura.",
    /// `value` is the reason, here and in the next two.
    NeedsTaxablePerson "Este motivo só serve se o cliente for empresa ou tiver atividade aberta. Escolha o cliente, com o NIF dele, ou ponha IVA nesta linha. Se a ficha diz que é particular e não é, corrija-a.",
    NeedsCustomerNif "Este motivo só serve com o NIF do cliente na fatura. Escolha o cliente, com o NIF dele, ou ponha IVA nesta linha.",
    NeedsCustomerAddress "Este motivo só serve com o nome e a morada do cliente na fatura. Escolha o cliente e complete a ficha dele, ou ponha IVA nesta linha.",
    /// The QR code only has room for three.
    TooManyRegions "O documento tem mais de três regiões de IVA. Divida-o.",
    TooLarge "O total é demasiado alto para um só documento. Divida-o.",
    /// The PDF doesn't have these letters, and this request issued nothing. `value` has them.
    CannotPrint "O PDF não sabe escrever {}. Retire ou troque esses caracteres.",
    /// Issuing refuses it for a reason that has no code.
    Refused "Não pode ser emitido assim. Reveja este ponto ou peça ajuda.",
    /// Someone has to confirm it.
    FutureDate "A data é futura. Depois deste documento, a série não aceita outro com uma data anterior.",
    /// Someone has to confirm it.
    ClockBehind "O relógio do servidor está atrasado em relação ao último documento. Confirme que a hora está certa antes de continuar.",
    /// Someone has to confirm it. Only in the lines of an invoice, and in a note that corrects just the VAT, where
    /// it's about the new rate. It's in the field that may be wrong, and
    /// `value` is what would go there. If the rate is the one of another kind of VAT in that region, it's in
    /// `vat_category`. If it's the one of that kind in other regions, it's in `tax_region`. If the two would
    /// change, it's about the whole line, with the region and the kind, as in `PT-AC INT`. There can be more than
    /// one, as in `PT-AC RED, PT-MA RED`. If nobody has that rate, it's in `vat_percent`, with the one that we know.
    UnusualVatRate "Confirme a região, o tipo de IVA e a taxa desta linha. {}.",
    /// Someone has to confirm it. The draft came with a copy of the database that was put back.
    FromACopy "Este rascunho veio de uma cópia de segurança e pode já ter sido emitido depois dela. Procure-o no seu e-mail ou nos PDF antes de o emitir outra vez.",
    /// Only a warning, in the lines of an invoice. A gift of something whose VAT was deducted has VAT, unless
    /// it's a sample or a small gift (Código do IVA, articles 3(3)(f) and 3(7)).
    FreeLine "O preço desta linha fica a zero. Uma oferta pode pagar IVA: confirme com o contabilista.",
    /// Someone has to confirm it.
    RepeatedReceipt "Já há um recibo deste documento com o mesmo valor e a mesma data. Confirme que não é o mesmo dinheiro antes de passar outro.",
    SamePassword "Escolha uma palavra-passe diferente da atual.",
    /// Whoever knows the name would know the password.
    PasswordIsLogin "A palavra-passe não pode ser igual ao nome de entrada.",
    InvalidUserCode "Use entre 1 e 30 caracteres: letras sem acentos, algarismos e ._@-.",
    /// Of the company, when signing in with it.
    InvalidCompanyNif "O NIF de uma empresa tem 9 algarismos. Confirme se não falta nenhum.",
    /// Only one address, without a name around it. Letters with accents too, because not every server takes them.
    InvalidEmail "Escreva um só endereço de email, como nome@exemplo.pt, sem espaços, vírgulas nem letras com acentos.",
    EmailInUse "Este é o endereço que está na ficha. Mude-o ou tire-o primeiro, e só depois o apague do histórico.",
    /// Only with `never_accepted`.
    EmailWasAccepted "O cliente aceitou receber faturas neste endereço, e esse registo guarda-se enquanto a lei o pedir. Só se apaga se o endereço estava errado e era de outra pessoa.",
    InvalidLogin "Use entre 3 e 100 caracteres: letras sem acentos, algarismos e ._@+-.",
    // Only in receipts.
    /// `value` is what was received in the lines.
    DoesNotAddUp "O que recebeu destes documentos soma {}\u{a0}euros, e os pagamentos têm de dar o mesmo. Se recebeu só uma parte, baixe o valor dos documentos. Se recebeu a mais, registe só a parte que paga estes documentos.",
    /// Of something withheld. Our choice: the receipt says what each document settles.
    NotInReceipt "Esta retenção é de um documento que não está no recibo. Junte o documento ou retire a retenção.",
    /// Of stamp duty that was withheld (Portaria n.º 302/2016, annex I, 4.4.4.16.2).
    NotAnItem "No imposto do selo, escreva só o código da verba, como 22.2. É o número que ela tem na Tabela Geral do Imposto do Selo.",
    /// Another line of the receipt has the same document. Our choice.
    RepeatedDocument "Este documento está repetido. Junte os valores numa só linha.",
    /// It was paid, or credit notes took it all.
    NothingOutstanding "Neste documento já não falta receber nada. Retire-o do recibo.",
    /// `value` is what is outstanding, after the credit notes and the other receipts. Never zero.
    MoreThanOutstanding "Neste documento só falta receber {}\u{a0}euros, já com o que o cliente reteve. Baixe o valor.",
    Zero "Tem de ser mais do que zero. Corrija o valor ou retire a linha.",
    /// Only invoices and debit notes.
    NotReceivable "Só se passam recibos de faturas e de notas de débito. Retire este documento.",
    /// An invoice-receipt.
    PaidWhenIssued "Esta fatura-recibo já está paga, e o recibo era do mesmo dinheiro. Retire-a.",
    DocumentCancelled "Este documento foi anulado. Retire-o do recibo.",
    /// Even if it's the same person, with two records.
    OtherCustomer "Este documento é de outra ficha de cliente. Passe um recibo à parte para ele.",
    /// The receipt would have to separate the VAT (Decreto-Lei n.º 71/2013, annex, article 6(3)).
    CashVat "Este documento está no regime de IVA de caixa. O programa ainda não passa esses recibos. Retire-o deste recibo.",
    /// Nobody knows if two final consumers are the same person.
    OneDocumentEach "Sem cliente identificado, cada recibo é de um só documento. Passe um recibo para cada um.",
    /// Our choice: a receipt is of what was already received.
    PaymentAfterReceipt "O pagamento tem uma data posterior à do recibo. Corrija uma das datas.",
    /// Our choice, even if someone confirms a receipt with a date in the future.
    PaymentInFuture "O pagamento tem uma data que ainda não chegou. Se a data está errada, corrija-a. Se ainda não recebeu, espere por esse dia.",
    /// Our choice. `value` is the date of the document.
    BeforeDocument "Este documento é de {}, e o recibo não pode ser anterior. Mude a data do recibo.",
    // Only in the draft of a sale, in what was already received.
    /// The type of the document is the last thing to choose, so the draft keeps it. Our choice.
    OnlyInInvoiceReceipts "Uma fatura não diz o que já recebeu. Se recebeu tudo, escolha uma série de faturas-recibo. Se recebeu só uma parte, emita a fatura e passe depois um recibo.",
    /// `value` is how much. That an invoice-receipt is of all of it is our choice (docs/duvidas-at.md, 5.24).
    PaidTooLittle "Faltam {}\u{a0}€. Corrija os valores ou escolha «Só uma parte»: sai uma fatura, e depois o recibo do que recebeu. Se o cliente lhe reteve imposto, escreva-o.",
    /// `value` is how much.
    PaidTooMuch "Os pagamentos e a retenção somam mais {}\u{a0}€ do que o total. Corrija os valores, ou o preço.",
    NothingToPay "O total é zero, e por isso não há nada para receber. Passe uma fatura.",
    /// AT, frequently asked questions 5813 and 5855.
    SoldBefore "Vendeu num dia e recebeu noutro. Passe uma fatura e, do que recebeu, um recibo. Se foi no mesmo dia, corrija as datas.",
    /// An advance payment needs an invoice on the day it comes in (Código do IVA, article 36(1)(c)).
    PaidBeforeSale "Recebeu antes do dia da venda. Se foi no mesmo dia, corrija as datas. Se é um adiantamento que recebeu hoje, ponha na linha o dia de hoje e escreva na descrição que é um adiantamento. Se o recebeu noutro dia, já devia ter passado um documento: fale com o contabilista.",
    PaymentAfterDocument "O pagamento tem uma data posterior à do documento. Corrija uma das datas.",
    /// Someone has to confirm it, in each payment. It was due on the day in which it was paid (Código do IVA, article 36(1)(c)).
    PaidEarlier "Vendeu e recebeu antes da data deste documento. Confirme as datas. A fatura devia ter saído no dia em que recebeu. Se só está atrasada, emita-a na mesma. Se está a passar outra no lugar de uma que anulou, ficam as datas verdadeiras.",
    /// Only a warning, and nobody has to confirm it (Código do IRS, article 101-B(1) and (2)).
    WithheldAndWaived "Tem retenção e também a dispensa. Só combinam se uma parte for reembolso de despesas ou comissões. Se não for o caso, tire uma das duas. Na dúvida, fale com o contabilista.",
    /// Someone has to confirm it. `value` is the number of the invoice or of the debit note that the customer owes.
    MayPayInvoice "Este cliente tem por receber {}, com este mesmo valor. Se é esse dinheiro, não emita outra: registe o pagamento dessa, ou a venda fica faturada duas vezes.",
    /// Someone has to confirm it. `value` is the number of the other document and the time when it was saved, as in
    /// `FR A/12 10:15`.
    RepeatedPayment "Já registou este valor, deste cliente e deste dia: {}. Se é outra venda, continue.",
    /// Someone has to confirm it, also in a receipt. Nobody has to have done anything wrong (Lei Geral Tributária, article
    /// 63-E(1), (3) and (6)).
    LargeSaleInCash "A lei proíbe pagar ou receber em numerário em transações de 3000\u{a0}€ ou mais. Para particulares não residentes, o limite é de 10\u{a0}000\u{a0}€. Se ainda puder, peça transferência. Se já o recebeu, registe-o como foi e fale com o contabilista.",
    /// It would have to separate what the law asks for (Decreto-Lei n.º 71/2013, annex, article 6(3)).
    CashVatReceipt "O programa ainda não passa faturas-recibo no regime de IVA de caixa. Passe uma fatura e fale com o contabilista: o recibo ainda não se faz aqui.",
    // Only when cancelling.
    /// Of an invoice or a debit note. The receipts have to be cancelled first.
    HasReceipts "Este documento tem recibos. Anule primeiro os recibos. Se foi uma devolução ou um desconto, não o anule: faça uma nota de crédito.",
    /// Someone has to say that the customer doesn't have it (AT, frequently asked question 2764). What to
    /// do with a file is our choice (docs/duvidas-at.md, 5.13).
    OriginalNotRecovered "Confirme que o cliente não ficou com o original. Se o tem em papel, peça-lho. Se o recebeu por email, peça-lhe que o apague. Se não conseguir, não anule. Se é uma fatura com os dados do cliente errados, escolha \"Creditar tudo e faturar de novo\". Nos outros casos, fale com o contabilista antes de fazer outra coisa.",
    /// The person saw that nobody had it. Read the document again, and ask where the original is.
    OriginalWasPrinted "Nada foi anulado. Entretanto, alguém descarregou o original. Confirme que o cliente não ficou com ele antes de anular.",
    /// Of an invoice, before its credit and debit notes (Despacho n.º 8632/2014, 3.3.8).
    HasNotes "Este documento tem notas de crédito ou de débito. Só se anula depois delas, e só se também foram um engano. Se a venda existiu, corrija o resto com outra nota.",
    /// Of a note, before the ones after it that count with it. Our choice (docs/duvidas-at.md, 7.15).
    HasLaterNotes "Há notas mais recentes sobre a mesma fatura que contam com esta. Anule-as primeiro, da última para a primeira.",
    /// Of a credit note, while the invoice that came after it still counts. Without the note, the sale would have
    /// two invoices.
    HasReplacement "A fatura {}, que saiu no lugar da errada, conta com o que esta nota levou. Só se anula depois dessa.",
    // Only when another invoice takes the place of a wrong one.
    /// The program can't move what was paid to the new invoice yet. The receipt is true, so nobody is told to cancel
    /// it, nor to credit the invoice and stay without one.
    ReceiptsStay "Esta fatura já tem recibos, e o programa ainda não sabe passar o que foi pago para a fatura nova. Não anule um recibo do que recebeu, nem credite a fatura sem passar a nova. Fale com o contabilista.",
    /// The invoice to replace is an invoice-receipt. Whoever credits it can't say in the draft of the new one which one it
    /// corrects, and it has to (Ofício-Circulado n.º 25131/2026, 66), so nobody is told to.
    InvoiceReceiptStays "Esta fatura-recibo diz que já está paga, e o programa ainda não sabe passar isso para outra. Se o cliente lhe devolveu o original, anule-a e emita outra, com o dia em que recebeu. Se não recebeu o dinheiro, a nova é uma fatura, e não uma fatura-recibo. Se o original não voltou, fale com o contabilista.",
    /// `value` is the number of the one that is in its place.
    Replaced "Esta fatura já tem outra no lugar dela, a {}. Se essa também tiver um erro, corrija essa.",
    /// Nothing of what the invoice says about the customer would change.
    SameCustomer "A fatura nova ficava com os mesmos dados do cliente. Corrija a ficha ou escolha outra. O valor, a data e a descrição ainda não se podem mudar aqui.",
    /// Units came back for less than they cost, and what is left isn't of any unit.
    ValueWithoutUnits "Há unidades devolvidas por menos do que custaram, e a fatura nova não pode levar só essa diferença. Fale com o contabilista.",
    /// `value` has the numbers of the debit notes. They would stay with the wrong customer.
    DebitNotesOfOther "Esta fatura tem notas de débito, que ficavam em nome do cliente errado: {}. O programa ainda não sabe passá-las para a fatura nova. Fale com o contabilista.",
    /// The credit note that was chosen isn't the one that took everything that was left.
    NotTheLastNote "Esta não é a nota que creditou o que restava da fatura. Escolha a última.",
    /// `value` is the date of the credit note. The new invoice can't be before it.
    NoteInFuture "A nota de crédito é de {}, que ainda não chegou, e a fatura nova não pode ser anterior. Emita-a nesse dia.",
    /// Someone has to confirm it. The program can't know why the invoice was credited.
    SaleStands "Confirme que a venda aconteceu e se mantém. Se o cliente devolveu tudo ou desistiu, não há fatura nova.",
    /// Someone has to confirm it. `value` is the largest difference: in the amount without VAT, in the VAT or in the
    /// total, which can be the same. The notes before this one were already
    /// rounded, and the last one takes what is left. It has no limit, because the new invoice is right.
    CentsDiffer "A fatura nova e a nota de crédito diferem em {}\u{a0}euros, na base, no IVA ou no total, pelos arredondamentos das notas anteriores. As linhas são as mesmas.",
    /// Someone has to confirm it. `value` is how much less it is, without VAT. The credit notes before the last one still
    /// count, unless they are in `undone_notes`, and then the sale is what it was before them.
    LessThanInvoice "A fatura nova tem menos {}\u{a0}euros, sem IVA, do que a errada, porque conta com as notas de crédito que já tinham saído. Confirme que foram devoluções ou descontos verdadeiros. Se alguma só serviu para desfazer a fatura, escolha-a, e a venda volta a ficar inteira.",
    /// Someone has to confirm it, for each note in `undone_notes` that says that units came back. `value` is its number.
    UnitsNotReturned "A nota {} diz que o cliente devolveu unidades, e a fatura nova volta a cobrá-las. Confirme que elas não voltaram mesmo.",
    /// Someone has to confirm it. The VAT was corrected after a note that only undid the invoice, and the new one has the
    /// right rate in all of it. There is one for each rate that changed. `value` has the rate that it had, the one that it
    /// has now and how much the VAT differs, as in `6 23 6.80`.
    VatCorrectedSince "O IVA foi corrigido {} depois de uma nota que só servia para corrigir a fatura. A fatura nova leva a taxa certa em tudo, e por isso o IVA não é o que essa nota tirou.",
    /// The new invoice isn't what was left in the lines of the wrong one, by more than two cents at some rate. That isn't
    /// rounding, so nobody can confirm it.
    NotTheSameAmount "A fatura nova não dava o que resta nas linhas da fatura errada, e nada saiu. Fale com quem gere o programa.",
    // Only in credit and debit notes.
    /// Only a warning, in a note for everything that is left. `value` has the numbers of the debit notes, which it doesn't take
    /// (docs/duvidas-at.md, 7.3).
    DebitNotesStay "Esta nota não tira o que as notas de débito acrescentaram. Se o cliente ainda não as pagou, continua a devê-las: {}.",
    /// Only a warning, in a credit note. `value` has how much, from two cents (docs/duvidas-at.md, 7.1).
    BaseMoves "O valor sem IVA desta nota fica a {}\u{a0}€ da soma das linhas, para as notas somarem o total da fatura. O total está certo, e este aviso não impede a emissão.",
    /// Only a warning, in a credit note. `value` has how much, from half a cent (docs/duvidas-at.md, 7.1).
    VatDoesNotFit "Fica por creditar {}\u{a0}€ de IVA, que já não cabe nesta fatura. Se for a última nota, já não o recupera: diga-o ao contabilista. Este aviso não impede a emissão.",
    NotAnInvoice "Só se podem corrigir faturas. Uma nota errada anula-se.",
    InvoiceCancelled "A fatura foi anulada, e já não se corrige.",
    AlreadyCredited "A fatura já foi creditada por inteiro.",
    OtherVatScheme "A fatura tem outro regime de IVA. Escolha uma série com o mesmo.",
    BeforeInvoice "A nota não pode ser anterior à fatura. Mude a data.",
    ReturnOrDiscount "Diga se as unidades foram devolvidas ou se só o preço muda.",
    NoQuantity "Falta a quantidade a corrigir.",
    ChangesNothing "Não muda nada na fatura. Corrija-o ou retire a linha.",
    /// Only if the line has a value, and no line has units that come back.
    TooLittle "Não muda nada na fatura: o valor é inferior a um cêntimo, ou as notas anteriores já o levaram.",
    TooMuchQuantity "É mais do que o que resta da fatura. Baixe a quantidade.",
    PriceTooHigh "O preço é mais alto do que o da fatura. Baixe-o.",
    TooMuchValue "O valor é mais do que o que resta da linha. Baixe-o.",
    TooMuchInTotal "O total é mais do que o que resta da fatura. Baixe um pouco o preço.",
    OnlyVat "Uma nota que só corrige o IVA leva cada linha uma vez, e mais nada.",
    SameRate "A linha já tem esta taxa de IVA. Escolha a certa.",
    OtherKindOfNote "O IVA a mais corrige-se com uma nota de crédito, e o que falta com uma de débito.",
    DebitedBefore "Esta linha tem uma nota de débito, que é preciso anular primeiro.",
    BeforeOtherNotes "Há notas mais recentes sobre esta fatura. Mude a data.",
    VatInPrice "O que um consumidor final pagou já tinha o IVA. Só segue se o preço tiver sido combinado sem ele.",
    // Only in the particulars of a company.
    /// This kind of company doesn't have it.
    NotOfThisKind "Este tipo de empresa não tem este dado. Deixe-o em branco.",
    /// With more than two decimals, or with more digits than what is kept.
    NotAnAmount "Escreva um valor em euros, com duas casas decimais no máximo e até 13 algarismos antes delas.",
    /// More than the capital.
    MoreThanCapital "Não pode ser mais do que o capital social. Corrija um dos dois.",
    /// Someone answered that it's half of the capital or less.
    MoreThanHalfCapital "É mais de metade do capital social. Corrija o valor, ou mude a resposta.",
    /// Nobody confirmed that the answer is still right.
    CapitalChanged "O capital social mudou. Diga outra vez se o capital próprio passa de metade dele, ou que ainda não sabe.",
    RepeatedRegistration "Este registo já está na lista. Retire um dos dois.",
    /// It's in the company, and wasn't sent.
    UnknownRegistration "A empresa tem um registo que esta versão do programa não conhece. Não se pode mudar nem retirar aqui.",
    /// Our choice.
    TooManyRegistrations "Só cabem 50 registos. Retire os que já não usa.",
    // Only when sending a document by email. Its number exists, and nothing that happens here changes that.
    /// Whoever installed the program didn't say which mail server to use.
    NoMailServer "Este programa ainda não sabe enviar email. O documento está emitido: descarregue o PDF e envie-o da sua caixa.",
    /// The answers of the customers would have nowhere to go.
    CompanyWithoutEmail "Falta o email da empresa, para onde respondem os clientes. Peça-o a um administrador. Entretanto, pode descarregar o PDF.",
    /// It came with a copy of the database that was put back, and the answers could go to someone else.
    CompanyEmailFromACopy "O email da empresa, para onde respondem os clientes, veio de uma cópia de segurança. Peça a um administrador que confirme que ainda está certo. Entretanto, pode descarregar o PDF.",
    /// It has no record, so nobody could have written an email in it.
    NoCustomerRecord "Este documento é de um consumidor final, sem ficha. Descarregue o PDF.",
    CustomerWithoutEmail "Este cliente não tem email na ficha.",
    /// The law wants the acceptance of whoever gets it (Código do IVA, article 36(10)).
    CustomerNotAsked "Falta perguntar ao cliente se aceita receber documentos por email. Escreva a resposta na ficha.",
    CustomerRefused "Este cliente não quer receber documentos por email. Entregue-lhe o papel.",
    EmailFromACopy "O email deste cliente veio de uma cópia de segurança. Confirme na ficha que ainda está certo.",
    /// The customer would get something that no longer counts.
    CancelledIsNotSent "Este documento foi anulado, por isso não se envia.",
    /// The program can't make the PDF of one of these yet.
    RecoveredIsNotSent "Este documento foi recuperado depois de repor uma cópia de segurança, e o programa ainda não faz o PDF dele. O cliente já tem o original. Se precisar de outro, fale com quem gere o programa.",
    /// Someone else, or this person in another window.
    StillSending "Este documento está a ser enviado neste momento. Espere um minuto e veja o que aconteceu.",
    /// Only when cancelling a document or a receipt. Until it's known, nobody can say whether the customer has the original.
    BeingSent "Este documento está a ser enviado por email neste momento. Nada foi anulado. Espere um minuto e veja se seguiu.",
    /// Nothing was ever sent to it, or someone said since then that it was a mistake.
    AddressNotConfirmed "Confirme que este endereço está certo.",
    /// `value` is the day.
    NotAMistake "Este endereço guarda-se até {}, com o documento que seguiu para lá. Antes disso, só se apaga o de um envio marcado como engano.",
    /// `value` is the day.
    TooSoonToErase "Este endereço guarda-se até {}, para se saber para quem foi. Se o apagar já, deixa de se saber.",
    // Only in a new series.
    SeriesCodeCharacters "Só pode ter letras sem acentos e algarismos, com um ponto, um hífen ou um traço em baixo entre eles.",
    /// The AT keeps these for its own programs, and doesn't take them from others.
    SeriesCodeOfTheAt "Não pode começar por AT, que é das Finanças. Escolha outro começo.",
    /// Open or closed, or of a document that was recovered.
    SeriesCodeTaken "A empresa já usou este código para este tipo de documento, e um código nunca se repete. Escolha outro.",
    /// `value` has its code. Nobody can delete a series, so the screen never makes a second one for the same documents.
    SeriesAlreadyOpen "Já há uma série aberta para estes documentos: {}.",
    MayHaveBeenUsed "A empresa foi reposta de uma cópia, que não sabe que códigos se usaram depois dela. Confirme que este nunca foi usado, ou escolha outro.",
    OnlyWithCertificate "Uma série de formação não leva o código da AT. Deixe em branco.",
}

impl FieldCode {
    /// Whether the text only makes sense with a `value`.
    pub const fn needs_value(self) -> bool {
        matches!(
            self,
            Self::TooShort
                | Self::DateBeforeLast
                | Self::CannotPrint
                | Self::DoesNotAddUp
                | Self::MoreThanOutstanding
                | Self::BeforeDocument
                | Self::NoteInFuture
                | Self::DebitNotesStay
                | Self::HasReplacement
                | Self::Replaced
                | Self::CentsDiffer
                | Self::LessThanInvoice
                | Self::NotAMistake
                | Self::TooSoonToErase
                | Self::UnitsNotReturned
                | Self::VatCorrectedSince
                | Self::DebitNotesOfOther
                | Self::BaseMoves
                | Self::VatDoesNotFit
                | Self::UnusualVatRate
                | Self::PaidTooLittle
                | Self::PaidTooMuch
                | Self::MayPayInvoice
                | Self::RepeatedPayment
                | Self::SeriesAlreadyOpen
        )
    }

    /// Whether there can be a `value` that the text doesn't mention.
    pub const fn may_have_value(self) -> bool {
        matches!(
            self,
            Self::LockedNif
                | Self::LockedName
                | Self::NeedsTaxablePerson
                | Self::NeedsCustomerNif
                | Self::NeedsCustomerAddress
        )
    }

    pub fn detail(self, value: Option<&str>) -> String {
        let value = value.unwrap_or("?");
        match self {
            // As people write amounts here. `value` stays as in the rest of the contract.
            Self::DoesNotAddUp
            | Self::MoreThanOutstanding
            | Self::CentsDiffer
            | Self::LessThanInvoice
            | Self::BaseMoves
            | Self::VatDoesNotFit
            | Self::PaidTooLittle
            | Self::PaidTooMuch => self.text().replace("{}", &value.replace('.', ",")),
            Self::UnusualVatRate => self.text().replace("{}", &usual(value)),
            Self::RepeatedPayment => self.text().replace("{}", &at_what_time(value)),
            Self::VatCorrectedSince => self.text().replace("{}", &corrected(value)),
            _ => self.text().replace("{}", value),
        }
    }
}

/// The rates and the amount in `6 23 6.80`, as people write them.
fn corrected(value: &str) -> String {
    let parts: Vec<_> = value.split(' ').map(|it| it.replace('.', ",")).collect();
    match &parts[..] {
        [before, now, vat] => {
            format!("de {before}% para {now}%, uma diferença de {vat}\u{a0}euros,")
        }
        _ => value.into(),
    }
}

/// `FR A/12 10:15`, as people say it.
fn at_what_time(value: &str) -> String {
    match value.rsplit_once(' ') {
        Some((number, time)) => format!("{number}, às {time}"),
        None => value.to_string(),
    }
}

/// What we know about the VAT rate of a line, from what would go in the field that may be wrong: a kind of VAT,
/// regions, both, or another rate.
fn usual(value: &str) -> String {
    let (mut has_region, mut has_kind) = (false, false);
    let mut names = |codes: &str| {
        let names = codes.split(' ').map(|code| match code {
            "PT" => Some((true, "do continente")),
            "PT-AC" => Some((true, "dos Açores")),
            "PT-MA" => Some((true, "da Madeira")),
            "RED" => Some((false, "reduzida")),
            "INT" => Some((false, "intermédia")),
            "NOR" => Some((false, "normal")),
            _ => None,
        });
        let mut names: Vec<_> = names.collect::<Option<_>>()?;
        has_region |= names.iter().any(|(is_region, _)| *is_region);
        has_kind |= names.iter().any(|(is_region, _)| !is_region);
        names.sort_by_key(|(is_region, _)| *is_region);
        Some(
            names
                .into_iter()
                .map(|(_, name)| name)
                .collect::<Vec<_>>()
                .join(" "),
        )
    };
    let Some(names) = value
        .split(", ")
        .map(&mut names)
        .collect::<Option<Vec<_>>>()
    else {
        return format!(
            "Nesta região e com este tipo de IVA, conhecemos {}%. Se recebeu antes da fatura, conta a taxa do dia em que recebeu",
            value.replace('.', ",")
        );
    };
    let names = names.join(" ou a ");
    match (has_region, has_kind) {
        (true, true) => format!("A taxa que escreveu é a {names}"),
        (true, false) => format!("Com este tipo de IVA, a taxa que escreveu é a {names}"),
        _ => format!("Nesta região, a taxa que escreveu é a {names}"),
    }
}

/// One thing to correct, or to look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct FieldProblem {
    pub code: FieldCode,
    /// Where it is, as in RFC 6901: `/lines/1/quantity`. In RFC 9457 it starts with `#`. Here it
    /// doesn't. What comes from a record has the name of the record first: `/lines/1/product/unit`.
    pub pointer: String,
    /// As people count them, from 1. In a receipt and in the draft of a sale it can also be of the payments or of the withholdings,
    /// and `field` says which. `null` outside these lists.
    pub line: Option<u32>,
    /// Such as `quantity` or `product.unit`, and in a note `change.less.by`. Outside the lines, it starts with
    /// the list:
    /// `payments.date`. `null` if it's about the whole line or the whole request.
    pub field: Option<String>,
    /// What `detail` mentions, to write it in another language: the least number of characters in
    /// `too_short`, the first day in `date_before_last`, the characters in `cannot_print`, the sum of the
    /// lines in `does_not_add_up`, what is outstanding in `more_than_outstanding`, how much in `base_moves`,
    /// `vat_does_not_fit`, `cents_differ`, `less_than_invoice`, `paid_too_little` and `paid_too_much`, which document it is in `may_pay_invoice` and `repeated_payment`, the rates in `vat_corrected_since`, the number of the other invoice in `replaced` and `has_replacement`, the
    /// numbers of the notes in `debit_notes_stay` and `debit_notes_of_other`, what would go in the field in
    /// `unusual_vat_rate` and the date of the document in `before_document` and `note_in_future`. In `locked_nif` and `locked_name`, the
    /// characters that the PDF can't write, if any: the text doesn't say them. Nor does it say the reason, such as `M31`, in
    /// `needs_taxable_person`, `needs_customer_nif` and `needs_customer_address`.
    pub value: Option<String>,
    /// In Portuguese.
    pub detail: String,
}

impl FieldProblem {
    /// About something outside the lines. An empty name is the whole request, and `customer.city` is
    /// a field inside another.
    pub fn in_field(field: &str, code: FieldCode) -> Self {
        Self::at(parts(field).collect(), code, None)
    }

    /// About a line, counted from 1. The name is the same as in [`Self::in_field`], and an empty one is
    /// the whole line.
    pub fn in_line(line: u32, field: &str, code: FieldCode) -> Self {
        Self::in_item("lines", line, field, code)
    }

    /// About a line of what a note corrects, counted from 1. `list` is its place in `SaveNote`:
    /// `correction.lines` or `correction.vat.lines`.
    pub fn in_correction(list: &str, line: u32, field: &str, code: FieldCode) -> Self {
        let place = parts(list).chain([line.saturating_sub(1).to_string()]);
        Self::at(place.chain(parts(field)).collect(), code, None)
    }

    /// The same for another list, such as `payments`.
    pub fn in_item(list: &str, line: u32, field: &str, code: FieldCode) -> Self {
        let path = [list.into(), line.saturating_sub(1).to_string()];
        Self::at(path.into_iter().chain(parts(field)).collect(), code, None)
    }

    /// With what the text mentions. See [`FieldCode::needs_value`].
    #[must_use]
    pub fn with_value(self, value: &str) -> Self {
        Self {
            detail: self.code.detail(Some(value)),
            value: Some(value.into()),
            ..self
        }
    }

    pub(crate) fn at(path: Vec<String>, code: FieldCode, value: Option<String>) -> Self {
        let index = path.iter().position(|part| part.parse::<u32>().is_ok());
        let line = index.and_then(|place| path[place].parse::<u32>().ok());
        let mut names = path.clone();
        if let Some(place) = index {
            names.remove(place);
            // The usual ones, so nobody has to say it.
            let list = path[..place].join(".");
            if ["lines", "correction.lines", "correction.vat.lines"].contains(&&*list) {
                names.drain(..place);
            }
        }
        let escape = |part: &String| format!("/{}", part.replace('~', "~0").replace('/', "~1"));
        Self {
            code,
            pointer: path.iter().map(escape).collect(),
            line: line.map(|line| line.saturating_add(1)),
            field: (!names.is_empty()).then(|| names.join(".")),
            detail: code.detail(value.as_deref()),
            value,
        }
    }
}

fn parts(field: &str) -> impl Iterator<Item = String> {
    let parts = field.split('.').filter(|part| !part.is_empty());
    parts.map(String::from)
}

/// The body of every answer that isn't a success, as `application/problem+json` (RFC 9457).
///
/// `code` tells what happened, so there is no `type`. Without one, the RFC wants the name of the
/// HTTP status in `title`, which says nothing to people, so there is no `title` either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Problem {
    pub status: u16,
    pub code: Code,
    /// In Portuguese, to show to people.
    pub detail: String,
    /// What to correct or, in `needs_confirmation`, the text of each one in `to_confirm`.
    pub errors: Vec<FieldProblem>,
    /// The ones that someone still has to confirm.
    pub to_confirm: Vec<Warning>,
    /// Seconds. The same as in `Retry-After`.
    pub retry_after: Option<u32>,
    /// To find what happened in the log of the server.
    pub support_id: Option<String>,
}

impl From<Code> for Problem {
    fn from(code: Code) -> Self {
        Self {
            status: code.status(),
            code,
            detail: code.detail().into(),
            errors: Vec::new(),
            to_confirm: Vec::new(),
            retry_after: None,
            support_id: None,
        }
    }
}

/// Reads the body of a request. The problem says where the first mistake is, but never repeats what
/// was sent, which can be a password. The name of a field that nobody knows was also sent, so then it's
/// the place of what has that field.
///
/// This only looks at the shape. The server still has to look at the values, including the character
/// U+0000, which Postgres can't keep in a text.
pub fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, Problem> {
    let invalid = |path| Problem {
        errors: vec![FieldProblem::at(path, FieldCode::Invalid, None)],
        ..Code::InvalidRequest.into()
    };
    let mut json = serde_json::Deserializer::from_slice(body);
    let content = serde_path_to_error::deserialize(&mut json).map_err(|error| {
        let part = |part: &Segment| match part {
            Segment::Seq { index } => Some(index.to_string()),
            Segment::Map { key } => Some(key.clone()),
            // In JSON it's also the name of a field: `{"lines": []}`.
            Segment::Enum { variant } => Some(variant.clone()),
            Segment::Unknown => None,
        };
        let mut path: Vec<_> = error.path().iter().filter_map(part).collect();
        // Then the last name wasn't looked at yet, and can be anything.
        if error.inner().classify() != Category::Data {
            path.clear();
        }
        // Serde has no other way of telling them apart.
        let message = error.inner().to_string();
        if ["unknown field", "unknown variant"]
            .iter()
            .any(|it| message.starts_with(it))
        {
            let unknown = path
                .last()
                .is_some_and(|last| message.contains(&format!("`{last}`")));
            if unknown {
                path.pop();
            }
        }
        invalid(path)
    })?;
    json.end().map_err(|_| invalid(vec![]))?;
    Ok(content)
}
