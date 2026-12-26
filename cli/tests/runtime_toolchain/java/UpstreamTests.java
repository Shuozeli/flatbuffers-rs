import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;

/** Runs every test of {@code JavaTest} and prints how many passed. */
public class UpstreamTests {
  public static void main(String[] args) throws Exception {
    int passed = 0;
    int failed = 0;
    for (Method method : JavaTest.class.getMethods()) {
      if (method.getAnnotation(org.junit.Test.class) == null) continue;
      try {
        method.invoke(new JavaTest());
        passed++;
      } catch (InvocationTargetException e) {
        System.err.println(method.getName());
        e.getCause().printStackTrace();
        failed++;
      }
    }
    if (failed != 0) System.exit(1);
    System.out.println(passed + " passed");
  }
}
