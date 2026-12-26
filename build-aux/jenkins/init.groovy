import jenkins.model.Jenkins
import hudson.security.HudsonPrivateSecurityRealm
import hudson.security.FullControlOnceLoggedInAuthorizationStrategy
import hudson.slaves.DumbSlave
import hudson.slaves.JNLPLauncher
import hudson.model.User
import jenkins.security.ApiTokenProperty
import org.jenkinsci.plugins.workflow.job.WorkflowJob
import org.jenkinsci.plugins.workflow.cps.CpsFlowDefinition

def j = Jenkins.get()
j.setNumExecutors(0)
if (!(j.securityRealm instanceof HudsonPrivateSecurityRealm)) {
    def realm = new HudsonPrivateSecurityRealm(false)
    def password = UUID.randomUUID().toString()
    realm.createAccount('admin', password)
    def file = new File(j.rootDir, 'secrets/crossdeskAdmin')
    file.text = password
    j.setSecurityRealm(realm)
    def strategy = new FullControlOnceLoggedInAuthorizationStrategy()
    strategy.setAllowAnonymousRead(false)
    j.setAuthorizationStrategy(strategy)
}
j.save()

// Keep the SSH helper independent of subsequent admin password changes.
def apiKey = new File(j.rootDir, 'secrets/crossdeskBuildToken')
if (!apiKey.exists()) {
    def admin = User.getById('admin', false)
    def tokens = admin.getProperty(ApiTokenProperty).tokenStore
    apiKey.text = tokens.generateNewToken('CrossDesk SSH build').plainValue
    admin.save()
}

['windows-cross': '/auth', 'windows-publisher': '/publish-auth'].each { name, folder ->
    if (j.getNode(name) == null) {
        def worker = new DumbSlave(name, '/home/jenkins', new JNLPLauncher())
        worker.setNumExecutors(1)
        worker.setMode(hudson.model.Node.Mode.EXCLUSIVE)
        j.addNode(worker)
    }
    new File(folder, 'agent').text = j.getComputer(name).getJnlpMac()
}
def job = j.getItem('CrossDesk-Windows') ?: j.createProject(WorkflowJob, 'CrossDesk-Windows')
job.setDefinition(new CpsFlowDefinition(new File('/opt/Jenkinsfile').text, true))
job.save()

def hybrid = j.getItem('CrossDesk') ?: j.createProject(WorkflowJob, 'CrossDesk')
hybrid.setDefinition(new CpsFlowDefinition(new File('/opt/Jenkinsfile.hybrid').getText('UTF-8'), true))
hybrid.save()

def locale = hudson.plugins.locale.PluginImpl.get()
locale.setSystemLocale('zh_CN')
locale.setIgnoreAcceptLanguage(true)
locale.save()
