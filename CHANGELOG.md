# Velux Control – ændringer

## Denne version
- Automatisk kontrol af nye versioner ved opstart og manuel kontrol i Indstillinger.
- Ny opdateringspopup med versionsnummer og ændringslog fra GitHub Release.
- Mulighed for at åbne APK-download fra popup'en. Android beder stadig om godkendelse af installationen.
- Forbedret fejlstatus for opdateringstjek.

## Gardiner og ESPHome
- Find ESPHome-cover-enheder via Native API.
- Tilknyt fundne covers til gardiner i appen.
- Åbn, luk, stop og indstil gardinposition.
- Gem gardiner, grupper og rækkefølge lokalt.

## Bemærk
- APK-download åbnes via Android. Automatisk installation uden brugerens godkendelse er ikke mulig.
- Automatisk oprydning af APK-filer i telefonens Downloads-mappe er endnu ikke implementeret.
- ESPHome API-forbindelsen skal fortsat testes mod den konkrete ESP32-installation.
