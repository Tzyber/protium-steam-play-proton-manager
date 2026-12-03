import { defineStore } from "pinia";
import { useLibraryStore } from "./libraryStore";

export type ViewId = "library" | "proton" | "cleanup" | "history";
export type ProtonSectionId = "installed" | "builtin" | "releases";

// Timer-handle lebt bewusst außerhalb des reaktiven Zustands (U-16): ein
// Timer-Objekt gehört nicht in den Snapshot, und nur eine Stelle schreibt ihn.
let notificationTimer: ReturnType<typeof setTimeout> | null = null;

const NOTIFICATION_AUTO_DISMISS_MS = 30_000;

export const useUiStore = defineStore("ui", {
  state: () => ({
    activeView: "library" as ViewId,
    /** appId des spiels im offenen detail-drawer. bewusst KEINE Game-referenz:
     *  ein rescan ersetzt scan.result komplett, eine gehaltene referenz würde
     *  veralten, und applyGameConfig (schreibt ins neue array) käme im drawer
     *  nie an. die appId bleibt über rescans stabil, der drawer löst sie live
     *  gegen scan.result.games auf. */
    selectedAppId: null as number | null,
    /** anzahl offener erklär-dialoge. die sperre des hauptinhalts leitet sich
     *  daraus zusammen mit drawer und bestätigungsdialog ab (siehe App.vue);
     *  so hebt das schließen eines verschachtelten dialogs die sperre des
     *  anderen nicht auf. */
    explanationCount: 0,
    /** generische offene modaldialoge (z. b. Bulk-Vorschau); die sperre des
     *  hauptinhalts leitet sich daraus zusammen mit drawer und
     *  bestätigungsdialog ab. */
    modalCount: 0,
    /** modal/drawer/dialog offen → hauptinhalt + sidebar via inert stillgelegt */
    inertMain: false,
    /** globale notification-toast. neueste überschreibt, auto-dismiss als fallback. */
    notification: null as { message: string } | null,
    /** einklapp-zustand der drei proton-hauptkategorien innerhalb der session. */
    protonSections: {
      installed: true,
      builtin: true,
      releases: true,
    } as Record<ProtonSectionId, boolean>,
  }),
  actions: {
    go(view: ViewId) {
      this.activeView = view;
      // Der Drawer lebt nur in der Library-Ansicht. Blieb die appId beim
      // Wechsel stehen, bliebe der Hauptinhalt dauerhaft inert (die Ableitung
      // in App.vue sieht `selectedAppId` weiterhin als gesetzt), und die
      // Navigation wäre gesperrt.
      if (view !== "library") this.selectedAppId = null;
    },
    openGame(appId: number) {
      this.selectedAppId = appId;
    },
    closeGame() {
      this.selectedAppId = null;
    },
    openExplanation() {
      this.explanationCount += 1;
    },
    closeExplanation() {
      this.explanationCount = Math.max(0, this.explanationCount - 1);
    },
    openModal() {
      this.modalCount += 1;
    },
    closeModal() {
      this.modalCount = Math.max(0, this.modalCount - 1);
    },
    // aus dem proton-manager in die nach compat-tool gefilterte library springen
    showLibraryForTool(internalName: string) {
      const lib = useLibraryStore();
      lib.reset();
      lib.compatTools = [internalName];
      this.activeView = "library";
    },
    /** fehler als kopierbare notification anzeigen. auto-dismiss nur als
     *  fallback: ohne timer klebte eine alte meldung dauerhaft. */
    showNotification(message: string) {
      if (notificationTimer) clearTimeout(notificationTimer);
      this.notification = { message };
      notificationTimer = setTimeout(() => {
        this.dismissNotification();
      }, NOTIFICATION_AUTO_DISMISS_MS);
    },
    dismissNotification() {
      if (notificationTimer) {
        clearTimeout(notificationTimer);
        notificationTimer = null;
      }
      this.notification = null;
    },
    setProtonSection(section: ProtonSectionId, open: boolean) {
      this.protonSections[section] = open;
    },
  },
});
