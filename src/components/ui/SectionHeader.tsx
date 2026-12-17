interface SectionHeaderProps {
  children: string;
}

export default function SectionHeader({ children }: SectionHeaderProps) {
  return (
    <div className="ui-section">
      <span className="ui-section__label">{children}</span>
    </div>
  );
}
