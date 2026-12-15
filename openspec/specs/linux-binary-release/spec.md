# linux-binary-release Specification

## Purpose

Позволяет скачать и запустить готовый бинарник ddterm на совместимой системе Linux amd64.

## Requirements

### Requirement: Архив с исполняемым файлом

Выпуск ddterm SHALL содержать архив `ddterm-linux-amd64.tar.gz` с исполняемым файлом `ddterm` для Linux amd64 и библиотекой VTE для GTK 4.

#### Scenario: Запуск из архива

- **WHEN** пользователь распаковывает архив на Linux Mint 22.3 с установленным GTK 4 и без системного пакета VTE для GTK 4
- **THEN** исполняемый файл `ddterm` запускается без установки пакетов и загружает VTE из распакованного архива
- **AND** для запуска не требуется Rust, Cargo или настройка `LD_LIBRARY_PATH`
