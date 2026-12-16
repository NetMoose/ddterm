# linux-binary-release Specification

## Purpose

Позволяет скачать и запустить готовый бинарник ddterm на совместимой системе Linux amd64.

## Requirements

### Requirement: Архив с исполняемым файлом

Выпуск ddterm SHALL содержать архив `ddterm-<версия>-linux-amd64.tar.gz` с исполняемым файлом `ddterm` для Linux amd64, VTE для GTK 4, ICU 74 и файлом `VERSION` в корне. Номер в имени архива и единственная строка VERSION SHALL совпадать с номером версии вложенного исполняемого файла без префикса `v`.

#### Scenario: Запуск из архива

- **WHEN** пользователь распаковывает архив на Linux Mint 22.3 с установленным GTK 4 и без системного пакета VTE для GTK 4
- **THEN** исполняемый файл `ddterm` запускается без установки пакетов и загружает VTE из распакованного архива
- **AND** для запуска не требуется Rust, Cargo или настройка `LD_LIBRARY_PATH`

#### Scenario: Проверка версии до и после распаковки

- **WHEN** бинарник сообщает `ddterm 0.5.0`
- **THEN** стандартная сборка и GitHub Actions предоставляют архив `ddterm-0.5.0-linux-amd64.tar.gz`
- **AND** рядом с `ddterm`, `lib/` и `licenses/` находится файл `VERSION` со строкой `0.5.0`
