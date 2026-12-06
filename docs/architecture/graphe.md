# Le graphe des commits

Ce document explique comment Fluxio passe d'une liste de commits au dessin du graphe. Le code
n'a que des commentaires d'une ligne : le raisonnement est ici.

Le calcul se fait en trois étapes, chacune dans son propre fichier et testée séparément.

| Étape | Fichier | Entrée → sortie |
|---|---|---|
| 1. Ordre d'affichage | `crates/fluxio-core/src/graph/order.rs` | commits en vrac → commits ordonnés |
| 2. Couloirs | `crates/fluxio-core/src/graph/layout.rs` | commits ordonnés → une `GraphRow` par ligne |
| 3. Tracé | `crates/fluxio-app/src/model/geometry.rs` | une `GraphRow` → des traits à dessiner |

## 1. Ordre d'affichage

Deux règles, dans cet ordre :

1. un enfant apparaît toujours **avant** ses parents ;
2. quand plusieurs commits sont possibles, le plus récent (date de committer) passe en premier ; en
   cas d'égalité, on garde l'ordre d'arrivée.

C'est l'équivalent de `git log --date-order`. Les branches s'entremêlent donc selon les dates, au
lieu d'être affichées l'une après l'autre.

Technique : algorithme de Kahn avec une file à priorité (tas) triée par date.

## 2. Couloirs

Un **couloir** est une colonne du graphe. On parcourt les commits de haut en bas, et chaque couloir
« attend » un commit précis : le parent du commit qui l'a ouvert.

Pour chaque commit :

1. **Placement du nœud.** Si des couloirs l'attendent, il prend le plus à gauche. Sinon (pointe de
   branche), il prend le couloir de HEAD si son premier parent est le commit de HEAD, sinon le
   premier couloir libre, ou en ouvre un nouveau à droite.
2. **Couloirs qui le rejoignent.** Les autres couloirs qui l'attendaient se terminent sur lui
   (segment `ToNode`) et deviennent libres.
3. **Parents.**
   - Le premier parent continue dans le couloir du nœud.
   - Chaque parent supplémentaire (merge) rejoint le couloir qui l'attend déjà, s'il en existe un.
     Sinon, il ouvre un nouveau couloir (segment `FromNode`).

Cinq règles fixent le rendu :

- **La branche courante reste en ligne droite à gauche.** Le couloir 0 est réservé au commit de
  HEAD dès le départ. Rien n'y est dessiné tant que ce commit n'est pas atteint.
- **Ce qui est posé sur HEAD prend son couloir.** Une pointe dont le premier parent est le commit de
  HEAD (typiquement le dernier stash) se place dans le couloir 0, juste au-dessus de HEAD.
- **Un couloir libéré n'est réutilisable qu'à la ligne suivante.** Sinon, une ligne qui se termine
  et une ligne qui commence partageraient le même point, et le dessin deviendrait ambigu.
- **Le couloir d'une racine attend une ligne de plus.** Un commit sans parent (branche orpheline)
  termine son couloir. Un commit sans rapport placé juste en dessous aurait l'air d'être son parent :
  le couloir reste donc vide sur la ligne suivante.
- **Un parent absent** (clone superficiel) laisse son couloir ouvert jusqu'en bas, sans erreur.

Exemple (rendu ASCII des tests, `*` = nœud, `'` = un couloir rejoint le nœud, `.` = un couloir part
vers un parent) :

```
*-.  m      m merge f : un couloir s'ouvre à droite pour f
| *  f      le couloir 0 attend b et passe
*-'  b      le couloir de f rejoint b
*    a
```

### Couleurs

La couleur dépend du **numéro de couloir** (`model/palette.rs`) ; teintes chaudes et froides
alternent pour que deux couloirs voisins se distinguent. Elle est stable tant que l'ordre des
branches ne change pas. Si un nouveau commit fait passer une branche devant une autre, les deux
échangent leurs couloirs, et donc leurs couleurs.

## 3. Tracé

Chaque ligne est dessinée indépendamment, dans un rectangle de 30 px de haut. Chaque couloir fait
18 px de large, et son axe est au milieu de sa colonne (`lane_x`).

| Élément de la ligne | Trait |
|---|---|
| Entrée du nœud (`has_incoming`) | du haut jusqu'au nœud |
| Couloir qui passe (`Through`) | vertical, de haut en bas |
| Couloir qui rejoint le nœud (`ToNode`) | descend dans son couloir, tourne et va à l'horizontale jusqu'au nœud |
| Parent supplémentaire (`FromNode`) | part du nœud à l'horizontale, tourne et descend dans son couloir |
| Sortie du nœud (`has_outgoing`) | du nœud jusqu'en bas |

Les traits tournent avec des coins arrondis, jamais en diagonale. Chaque
trait prend la couleur du couloir qu'il parcourt verticalement.
