// CODROID-PATCH: 样式改为 ?raw 内联。rsbuild 的 ?inline 是 CSS Modules inline
// 导出（返回类名映射），拿不到样式文本；?raw 才能得到整份 CSS 并从 <head>
// 首位注入，保持与本仓库覆盖令牌的先后顺序一致。
import { insertStyles } from "./internal/styles";
import css from "./styles.css?raw";

insertStyles(css);

export { Button, type ButtonProps } from "./button";
export { Checkbox, type CheckboxProps } from "./checkbox";
export { Combobox, type ComboboxItem, type ComboboxProps } from "./combobox";
export { ContextMenu, type ContextMenuProps } from "./context-menu";
export { Dialog, type DialogProps } from "./dialog";
export { Glass, type GlassProps } from "./glass";
export { Input, type InputProps } from "./input";
export { Menu, type MenuEntry, type MenuItem, type MenuProps } from "./menu";
export { Modal, ModalAction, ModalBody, ModalClose, ModalFooter, ModalHeader, ModalTitle, type ModalProps } from "./modal";
export { Progress, type ProgressProps } from "./progress";
export { Spinner, type SpinnerProps } from "./spinner";
export { RadioGroup, type RadioGroupItem, type RadioGroupProps } from "./radio-group";
export { ScrollArea, type ScrollAreaProps } from "./scroll-area";
export { SearchField, type SearchFieldProps } from "./search-field";
export {
  SegmentedControl,
  type SegmentedControlItem,
  type SegmentedControlProps,
} from "./segmented-control";
export { Select, type SelectItem, type SelectProps } from "./select";
export { Sheet, type SheetProps, type SheetSnapPoint } from "./sheet";
export {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupAction,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuAction,
  SidebarMenuBadge,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarMenuSub,
  SidebarMenuSubButton,
  SidebarMenuSubItem,
  SidebarProvider,
  SidebarSeparator,
  SidebarTrigger,
  useSidebar,
  type SidebarCollapsible,
  type SidebarContextValue,
  type SidebarGroupProps,
  type SidebarMenuActionProps,
  type SidebarMenuButtonProps,
  type SidebarMenuItemProps,
  type SidebarMenuSubButtonProps,
  type SidebarProps,
  type SidebarProviderProps,
} from "./sidebar";
export { Slider, type SliderProps } from "./slider";
export { Stepper, type StepperProps } from "./stepper";
export { Switch, type SwitchProps } from "./switch";
export { TabBar, type TabBarItem, type TabBarProps } from "./tab-bar";
export { Toolbar, ToolbarTitle, type ToolbarEntry, type ToolbarItem, type ToolbarProps, type ToolbarTitleProps } from "./toolbar";
