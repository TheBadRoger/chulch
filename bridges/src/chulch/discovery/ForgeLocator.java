package chulch.discovery;

import java.nio.file.Path;
import java.util.Map;
import java.util.stream.Stream;
import net.minecraftforge.fml.loading.moddiscovery.AbstractJarFileModLocator;

public final class ForgeLocator extends AbstractJarFileModLocator {
    @Override public String name() { return "chulch"; }
    @Override public void initArguments(Map<String, ?> arguments) {}
    @Override public Stream<Path> scanCandidates() { return SharedJars.selected().stream(); }
}
