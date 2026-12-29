/**
 * Single import surface for the app's Font Awesome icon set.
 *
 * Icons are inline SVG, not a font and not OS emoji: a glyph like ✕ or 📄 is
 * drawn by whatever emoji/text font the platform ships (Apple Color Emoji,
 * Segoe UI Emoji, Noto Color Emoji), so the same button looks different — and
 * sometimes changes size — on macOS, Windows and Linux. Font Awesome renders
 * identical geometry everywhere.
 *
 * Import from here rather than from the `@fortawesome/*` packages directly:
 * the set stays curated, and every icon listed below is referenced by name so
 * it is tree-shaken into the bundle (no full icon library is shipped).
 */
export { FontAwesomeIcon } from "@fortawesome/react-fontawesome";

/** Type of an icon definition, for tables that store icons as data. */
export type { IconDefinition } from "@fortawesome/fontawesome-svg-core";

export {
    faAnglesLeft,
    faAnglesRight,
    faArrowUp,
    faArrowUpRightFromSquare,
    faBan,
    faBell,
    faBold,
    faBolt,
    faBookOpen,
    faBoxArchive,
    faBoxOpen,
    faBrain,
    faCalculator,
    faCaretDown,
    faCheck,
    faChevronDown,
    faChevronRight,
    faChevronUp,
    faCircle,
    faCircleCheck,
    faCircleHalfStroke,
    faCircleInfo,
    faCircleXmark,
    faClockRotateLeft,
    faClone,
    faCode,
    faCodeBranch,
    faCommentDots,
    faEllipsis,
    faEye,
    faEyeSlash,
    faFileArrowDown,
    faFileLines,
    faFilePen,
    faFolder,
    faFolderOpen,
    faGear,
    faGlobe,
    faHouse,
    faImages,
    faItalic,
    faLink,
    faListCheck,
    faListOl,
    faListUl,
    faMagnifyingGlass,
    faMicrophone,
    faMinus,
    faPaperclip,
    faPen,
    faPenToSquare,
    faPlug,
    faPlus,
    faPrint,
    faPuzzlePiece,
    faQuoteLeft,
    faRobot,
    faRotateLeft,
    faRotateRight,
    faScrewdriverWrench,
    faScroll,
    faSpinner,
    faStar,
    faStop,
    faStopwatch,
    faStrikethrough,
    faTerminal,
    faTrash,
    faTriangleExclamation,
    faVolumeHigh,
    faWandMagicSparkles,
    faWindowMaximize,
    faWindowMinimize,
    faWindowRestore,
    faXmark,
} from "@fortawesome/free-solid-svg-icons";

/** Outlined counterpart of `faStar`, used for "not a favorite yet". */
export { faStar as faStarOutline } from "@fortawesome/free-regular-svg-icons";
