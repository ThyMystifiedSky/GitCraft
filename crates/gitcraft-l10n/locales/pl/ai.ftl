ai-your-draft-changed-while-this-was =
    { "" }

    Twój szkic został zmieniony podczas generowania.

ai-generated-commit-message = Generowany komunikat commit
ai-use-generated-message = Użyj wygenerowanej wiadomości
ai-the-ai-size-limit-was-reached = Osiągnięto limit rozmiaru AI. GitCraft przygotował podsumowanie ze zmienionych plików.

ai-your-stash-title-changed-while-this =
    { $text }

    Tytuł Twojego staszu zmienił się podczas jego generowania.

ai-generated-stash-title = Nazwa wygenerowanego staszu
ai-use-generated-title = Użyj wygenerowanego tytułu

ai-generated-using-your-selected-ai-connection =
    { $text }

    Generowane przy użyciu wybranego połączenia AI. Przejrzyj wynik przed użyciem.

ai-create-commits-button =
    { $count ->
        [one] Utwórz { $count } Commit
        [few] Utwórz { $count } Commity
        [many] Utwórz { $count } Commitów
       *[other] Utwórz { $count } Commitów
    }

ai-create-commits-list =
    { $list }

    Możesz to cofnąć za pomocą Undo.

ai-create-commits-title =
    { $count ->
        [one] Tworzenie { $count } commit?
        [few] Tworzenie { $count } commitów?
        [many] Tworzenie { $count } commitów?
       *[other] Tworzenie { $count } commitów?
    }

ai-the-request-returned-no-error-details = Żądanie nie zwróciło żadnych szczegółów błędu. Spróbuj ponownie lub przetestuj połączenie w { core-ai-settings }.
ai-could-not-generate-a-commit-message = Nie można wygenerować wiadomości commitu. { $error }
ai-checking-which-files-to-share = Sprawdzanie, które pliki udostępnić…
ai-send-and-continue = Wyślij i kontynuuj
ai-send-these-untracked-files-to-ai = Wyślij te nieśledzone pliki do AI?
ai-writing-a-commit-message = Pisanie wiadomości commit…
ai-naming-the-stash = Nazewnictwo staszu…
ai-grouping-your-changes-into-commits = Grupowanie zmian w commity…
ai-review-commit-ai-context = Przejrzyj commit AI context
ai-close = Zamknij
ai-preset-name = Nazwa ustawienia
ai-instructions = Instrukcje
ai-ai-instruction-preset = Ustawienie predefiniowanego polecenia AI
ai-save-preset = Zapisz preset
ai-an-instruction-preset-already-has-that = Zapisana instrukcja ma już tę nazwę dla tej funkcji.
ai-delete-preset = Usuń preset
ai-explain-again = Wyjaśnij ponownie
ai-explain = Wyjaśnij: { $summary }
ai-explaining-the-commit = Wyjaśnij commit…
ai-what-changes = Co zmienia { $branch }
ai-explaining = Wyjaśnij { $branch }…
ai-no-branch-to-compare-with = Brak oddziału do porównania
ai-commit-or-stash-your-working-changes = Najpierw zcommituj lub odłóż swoje zmiany robocze, aby tylko te commity zostały ponownie skomponowane.

ai-recompose-commits-text =
    { $count ->
        [one] Najnowszy commit na tej gałęzi jest cofany (jego zmiany pozostają w folderze roboczym) i ponownie łączone w nowe commity z AI. Możesz przejrzeć wynik przed zatwierdzeniem, a Undo przywraca oryginalny commit.
        [few] { $count } najnowsze commity na tej gałęzi zostały cofnięte (ich zmiany pozostają w folderze roboczym) i ponownie skomponowane w nowe commity z użyciem AI. Możesz przejrzeć wynik przed zatwierdzeniem, a Undo przywraca oryginalne commity.
        [many] { $count } najnowszych commity na tej gałęzi jest cofanych (ich zmiany pozostają w folderze roboczym) i ponownie łączone w nowe commity z AI. Możesz przejrzeć wynik przed zatwierdzeniem, a Undo przywraca oryginalne commity.
       *[other] { $count } najnowszych commity na tej gałęzi jest cofanych (ich zmiany pozostają w folderze roboczym) i ponownie łączone w nowe commity z AI. Możesz przejrzeć wynik przed zatwierdzeniem, a Undo przywraca oryginalne commity.
    }

ai-recompose = Zrekomponuj

ai-recompose-commits-title =
    { $count ->
        [one] Rekomponuj { $count } commit z AI?
        [few] Rekomponuj { $count } commity z AI?
        [many] Rekomponuj { $count } commity z AI?
       *[other] Rekomponuj { $count } commity z AI?
    }

ai-explain-working-changes = Wyjaśnij zmiany robocze
ai-explaining-the-working-changes = Wyjaśnienie zmian w folderze roboczym…
ai-merging-both-sides = Łączenie obu stron…
ai-writing-the-pull-request = Pisanie pull request…
