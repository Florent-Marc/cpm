# Outils d’édition du pack

Les principales améliorations sont séparées en commits. Elles ne modifient les fichiers source qu’à travers un export explicite. Les packs RAR restent exportables en dossier, ZIP ou DNXPACK.

| Commande | Utilisation |
| --- | --- |
| Édition → Annuler / Rétablir | Historique des valeurs, ajouts et suppressions de paramètres du fichier courant |
| Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z | Historique du document, hors saisie des autres fenêtres d’outils |
| Champs typés | Booléens en cases à cocher, énumérations en listes, vecteurs en composantes X/Y/Z, quaternions W/X/Y/Z |
| Outils → Recherche | Recherche sans distinction de casse dans les noms de configurations, sections, paramètres et valeurs |
| Outils → Diagnostic | Contrôle du catalogue et des références locales ; une ligne ouvre le fichier, la section et rejoint le paramètre |
| File → Exporter | Diagnostic avant les options d’export ; corriger les erreurs, puis relancer le contrôle |
| Outils → Modèles | Arbre des OBJ du pack, y compris ceux sans configuration ; aperçu brut ou assemblé depuis une configuration |
| Aperçu → Actualisation automatique | Rechargement après environ 350 ms de pause de saisie, avec conservation de la caméra et des visibilités |
| Aperçu → Pièces | Arbre des pièces du modèle principal et des roues ; afficher, masquer, isoler ou sélectionner |
| Clic sur le modèle ou une arête de collision | Sélection de la pièce visible au premier plan, puis ouverture de sa section de configuration |
| Sélection d’une section dans l’éditeur | Repérage de la roue, du volant ou de la boîte correspondante en orange dans l’aperçu |
| Sélecteur de variante | Variantes diffuses de `MaterialVariants` ou de l’ancien champ `Textures` |
| Déplacer / Taille (boîte) | Poignées X/Y/Z pour modifier une Position ou les demi-dimensions d’une boîte Shape… |

## Historique et champs

L’historique est indépendant pour chaque fichier et reste disponible en changeant de configuration. Il conserve jusqu’à 100 états précédents, avec un budget de 16 Mio. Une nouvelle modification efface les états « rétablir ». Les créations et suppressions de fichiers utilisent toujours les commandes de gestion du pack, pas cet historique.

Une valeur numérique incomplète peut être conservée pendant la frappe, mais reste contrôlée avant export. Les valeurs importées invalides ou avec un format inhabituel restent éditables en texte afin de pouvoir les corriger. Aucun champ n’est normalisé simplement en l’affichant.

## Recherche et diagnostic

La recherche utilise les documents en mémoire et lit les autres configurations en arrière-plan, après une pause de saisie de 300 ms. Elle affiche au maximum 500 résultats. Relancer la requête pour actualiser les résultats après d’autres modifications.

Le diagnostic est un instantané en lecture seule du pack et des documents en mémoire. Il vérifie les erreurs et avertissements du catalogue, les ressources Model et Sound, ainsi que les références DefaultEngine, DefaultSounds et AttachedWheel. Une référence dans le pack doit désigner une configuration unique ; un autre pack non chargé est signalé en avertissement, car sa présence dans le jeu ne peut pas être vérifiée. Les références Sound sans extension sont résolues vers les fichiers .ogg de assets/dynamxmod/sounds ; les espaces de noms explicites sont acceptés. Les ressources de Minecraft ou d’un autre espace de noms absent sont signalées en avertissement. Ce contrôle ne couvre pas tous les sons des addons, les événements sounds.json ni les ressources Minecraft externes.

Les erreurs doivent être corrigées avant de continuer vers l’export. Les avertissements permettent de continuer. La vérification déjà présente dans le moteur d’export reste active. Le diagnostic ne charge pas la géométrie ni toutes les images d’un pack.

## Arbre et aperçu

L’arbre indexe les chemins OBJ et les configurations qui les utilisent. Il n’ouvre leurs textures et géométries qu’à la sélection. Les variantes et les réglages de pièce nécessitent l’ouverture depuis une configuration ; l’aperçu OBJ seul est en lecture seule. Le navigateur doit être rouvert pour actualiser son index après des changements de Model. Les recherches et sélections ne naviguent pas pendant un export ou un diagnostic modal.

Un seul modèle est analysé à la fois ; une demande en attente plus récente remplace la précédente. Les chargements dépassés ne remplacent pas le modèle courant. Les limites de triangles, textures et tailles de fichiers du chargeur restent appliquées. Les changements de fichiers sur disque hors CPM ne sont pas surveillés.

Le clic 3D utilise les triangles visibles ; les arêtes de collision affichées sont prioritaires à proximité du pointeur. Les parties sans section associée renvoient à la racine. Le rendu reste statique : pas de simulation physique ni de braquage animé.

## Variantes diffuses

Exemple de configuration moderne :

```text
MaterialVariants{
    BaseMaterial: paint
    Variants: blue green
}
```

Le sélecteur propose `paint`, `blue`, `green`. Le matériau de base peut être remplacé par un matériau du MTL du même nom que la variante. Le MTL peut aussi déclarer des textures diffuses nommées :

```text
newmtl paint
Kd 1 1 1
map_Kd red.png default
map_Kd blue.png blue
```

Sans texture correspondante, le matériau conserve sa texture diffuse par défaut. Les noms sont comparés sans distinction de casse. Le choix de variante est un réglage d’aperçu et ne réécrit pas la configuration. Les roues utilisent leur propre catalogue de variantes et le même indice, avec retour à leur variante par défaut si l’indice n’existe pas. Les normal maps, shaders Minecraft et variantes indépendantes des feux ne sont pas simulés.

## Déplacer et redimensionner

1. Sélectionner une roue, un volant ou une boîte dans la vue 3D, son arbre de pièces ou la liste des sections.
2. Choisir **Déplacer**, ou **Taille (boîte)** pour une Shape de type BOX.
3. Faire glisser l’extrémité d’une flèche. La valeur apparaît pendant le geste ; le relâchement l’applique à la configuration et actualise le modèle.
4. **Échap** annule le geste. **Ctrl+Z** annule une manipulation appliquée. La grille facultative arrondit la valeur au pas choisi.

Les flèches suivent les axes du fichier DynamX et tiennent compte de ScaleModifier. Un axe dirigé vers la caméra peut ne pas être manipulable : changer de vue. Les demi-dimensions restent positives (minimum 0,001). Les alias anciens Position/Scale sont conservés et les composantes non modifiées gardent leur texte d’origine.

Le déplacement nécessite une Position explicite valide. Un volant placé automatiquement depuis l’OBJ doit d’abord recevoir une Position adaptée dans sa configuration. L’outil ne transforme pas automatiquement un pivot implicite en pivot manuel. Si la configuration a changé pendant un geste, l’application refuse l’écriture basée sur l’ancien état : attendre l’actualisation puis recommencer.

## Corriger ou forcer l’export

Dans le diagnostic lancé par **File → Exporter**, **Corriger** ferme la fenêtre et rejoint la première erreur (ou le premier avertissement) dans la configuration. Une ligne du diagnostic rejoint toujours directement le problème choisi. Relancer l’export après correction.

Si des erreurs de configuration subsistent, **Forcer l’export** ouvre les options d’export sans exiger leur correction. La fenêtre rappelle que le pack peut ne pas fonctionner en jeu. Ce choix s’applique uniquement à cet export ; un nouvel export repart du diagnostic normal. Le nom de sortie, les chemins, les limites de lecture et l’autorisation explicite de remplacement restent contrôlés. Une métadonnée illisible ou une opération de fichier impossible peut donc encore empêcher l’export. Sans erreur, **Continuer vers l’export** conserve le parcours normal. La publication OpenMPS garde sa validation obligatoire.


## Récupération automatique des brouillons

Lorsqu’un pack ou fichier est modifié, CPM prépare une sauvegarde en arrière-plan, au plus une fois toutes les 30 secondes. Le dossier `recovery/`, à côté du programme, conserve trois sauvegardes complètes par source. Pour les packs, les configurations en mémoire, les ajouts/suppressions et les ressources importées sont inclus. Les configurations et métadonnées sont conservées telles quelles, même si elles ne sont pas encore valides pour l’export. Une sauvegarde inachevée n’apparaît pas dans la liste.

Au lancement, les brouillons qui n’ont pas été exportés sont proposés. **Outils → Brouillons récupérables** permet aussi de retrouver ou supprimer les sauvegardes. Récupérer un pack ouvre une nouvelle copie de travail ; utiliser **Exporter** pour la conserver à l’emplacement voulu. Le pack d’origine n’est pas remplacé. Un fichier isolé conserve sa configuration ; les ressources externes ne sont incluses que pour les packs complets. Les sauvegardes déjà exportées restent disponibles dans la liste sans provoquer de proposition au démarrage.

Le dossier du programme doit être accessible en écriture. Une erreur de sauvegarde apparaît dans la barre d’état. Les dernières modifications depuis la sauvegarde terminée peuvent être perdues en cas d’arrêt brutal. Les gros packs sont copiés en entier, ce qui nécessite de l’espace disque.

## Arbre de scène et création de collisions

L’aperçu regroupe les pièces du modèle, les roues, le volant, les sièges et les sections Shape. La recherche filtre les noms ; chaque élément affichable possède un contrôle de visibilité. Les sièges sont représentés par un repère à leur Position. Les options d’affichage ne modifient pas le pack.

Choisir une pièce dans l’arbre ou par clic sur le modèle, puis **Créer une collision sur la pièce**. CPM ajoute une section Shape unique avec Type, Position et Scale calculés d’après les limites de la géométrie affichée, en tenant compte de ScaleModifier. La boîte est alignée sur les axes ; elle ne suit pas la forme exacte d’une pièce complexe. Les poignées permettent ensuite de l’ajuster. Ctrl+Z annule la création en une opération.

## Courbe moteur et rapports de boîte

Dans une configuration moteur, **Courbe moteur** ouvre les points RPMPower sur un graphique RPM/ratio. Déplacer les points ou saisir les valeurs numériques, puis **Appliquer**. Les RPM doivent croître, le ratio doit rester entre 0 et 1, et le dernier point doit atteindre MaxRPM. Les autres paramètres et commentaires restent conservés. Ctrl+Z annule l’application.

**Afficher les rapports de boîte** ajoute les Gear_N sous le graphique, triés par numéro. Leurs barres utilisent le même axe RPM et leurs valeurs RPMRange. Cliquer sur une barre met cette plage en évidence sur la courbe ; la plage SpeedRange en km/h est indiquée au survol et dans le récapitulatif du rapport sélectionné. La marche arrière garde ses vitesses négatives. Les rapports incomplets sont signalés et restent éditables dans les propriétés ; le graphique ne simule pas le changement automatique de vitesse et ne modifie pas les Gear_N.

## Écoute des sons

**Outils → Sons du pack** (également disponible dans les configurations de sons) liste les références Sound et les fichiers audio du pack. **Écouter**, **Pause**, **Reprendre** et **Arrêter** contrôlent la lecture. Volume et hauteur/vitesse sont des réglages d’écoute ; la boucle s’applique au prochain lancement. Fermer la fenêtre arrête le son.

Les références absentes apparaissent en rouge ; **Configuration** rejoint leur section. **Actualiser** relit les documents en mémoire après une correction. Le lecteur peut écouter OGG/Vorbis, WAV, MP3 et FLAC, mais les sons DynamX doivent rester en .ogg. Les fichiers sont lus depuis le dossier ou l’archive du pack (limite de 64 Mio par son), sans extraction permanente. Il s’agit d’une écoute de fichiers, sans mélange automatique des plages RPM du moteur.
