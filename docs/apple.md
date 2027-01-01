# Аккаунт Apple Developer: что настроить один раз

После этого GitHub сам подписывает Sandiq: сборки для iPhone уходят в TestFlight
([iphone.md](iphone.md)), а приложение для Mac подписывается, проверяется Apple и открывается
без предупреждений. Сертификат может выпустить только владелец аккаунта (Account Holder).

1. **Ключ.** [App Store Connect → Users and Access → Integrations](https://appstoreconnect.apple.com/access/integrations/api):
   Request Access, затем Team Keys → «+», имя `Sandiq`, роль **Admin** → Generate. Скачайте ключ
   (дают один раз) и не закрывайте страницу: с неё понадобится Issuer ID.
2. **Сертификат и секреты.** В «Терминале» на Mac:

   ```bash
   bash -c "$(curl -fsSL https://raw.githubusercontent.com/doossee/sandiq/main/scripts/release/apple-secrets.sh)"
   ```

   Скрипт возьмёт ключ из «Загрузок», проведёт через выпуск сертификата «Developer ID
   Application» и положит всё в секреты репозитория.
3. **Группа.** [Identifiers → App Groups → «+»](https://developer.apple.com/account/resources/identifiers/list/applicationGroup):
   `group.app.sandiq`.
4. **Два идентификатора.** [Identifiers → «+» → App IDs → App](https://developer.apple.com/account/resources/identifiers/list),
   Explicit: `app.sandiq.ios` и `app.sandiq.ios.autofill`. У обоих включите **App Groups**
   (Configure → `group.app.sandiq`) и **AutoFill Credential Provider**.
5. **Карточка приложения.** [App Store Connect → Apps → «+» → New App](https://appstoreconnect.apple.com/apps):
   iOS, имя `Sandiq` (занято — `Sandiq Passwords`), язык Russian, Bundle ID `app.sandiq.ios`,
   SKU `sandiq-ios`, Full Access.

Чего не хватает, скажет сама сборка: GitHub → Actions → iPhone и Mac signing check (кнопка Run workflow).

## Секреты

| Секрет | Что это | Кто видит |
|---|---|---|
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8` | ключ App Store Connect API, роль Admin | задачи `testflight` и `macos-sign` |
| `APPLE_DEVELOPER_ID` | закрытый ключ и сертификат «Developer ID Application», PEM подряд | только `macos-sign` |

Обе задачи идут на отдельных машинах, куда не ставятся пакеты npm. Если ключ утёк: ключ API
отзовите на странице из шага 1. Сертификат Developer ID отзывает Apple по письму на
product-security@apple.com; после отзыва сборки с этой подписью
уже не установить, поэтому это крайняя мера.

## Автозаполнение в Safari на Mac

Ещё не сделано. С платным аккаунтом оно возможно тем же способом, что на iPhone: расширение
внутри `Sandiq.app`, которому macOS отдаёт поля входа в Safari и других программах. Нужны
профили Apple (Developer ID) для приложения и расширения с правом AutoFill Credential Provider.
Без настоящей подписи macOS такое расширение не запускает, поэтому проверить его можно только
после шагов выше.
