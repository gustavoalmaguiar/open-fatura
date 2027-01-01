-- SPDX-License-Identifier: AGPL-3.0-or-later
-- A series that isn't for training always has the certificate of the program that created it.
--
-- Today this refuses nothing else: `series_only_for_training` and `series_without_certificate` already refuse every real
-- series. Those two have to go once there is a certificate, and this one stays.
alter table series add constraint series_real_with_certificate check (training or certificate > 0);
